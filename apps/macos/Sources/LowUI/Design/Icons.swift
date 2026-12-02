import SwiftUI

/// The icon set of ui-spec 3.9, by its names in `[icons]`: 16 x 16, shown on macOS as the
/// SF Symbol named in the token file, or drawn from path data where there is none (`logo`,
/// `thought`).
public enum Icon: String, CaseIterable, Hashable, Sendable {
    case alert
    case archive
    case arrowDown = "arrow_down"
    case arrowUp = "arrow_up"
    case attach
    case chat
    case check
    case chevronDown = "chevron_down"
    case chevronLeft = "chevron_left"
    case chevronRight = "chevron_right"
    case chevronUp = "chevron_up"
    case chip
    case clock
    case close
    case cloud
    case context
    case contrast
    case copy
    case diff
    case expand
    case collapse
    case download
    case edit
    case enter
    case error
    case external
    case eye
    case eyeOff = "eye_off"
    case file
    case filter
    case folder
    case info
    case inspector
    case key
    case keyboard
    case laptop
    case logo
    case more
    case offline
    case pause
    case pin
    case plan
    case play
    case plus
    case question
    case refresh
    case search
    case server
    case settings
    case shield
    case sidebar
    case stop
    case terminal
    case thought
    case trash
    case undo
    case usage
    case image
    case paperclip
    case fork
    case skill
    case globe
    /// The Agents tab, the sidebar's marker (ui-spec 6.1.6).
    case agents

    /// The token entry: the SF Symbol and the path data.
    public var paths: IconPaths {
        Tokens.icons[rawValue] ?? IconPaths(sf: nil, stroke: nil, fill: nil)
    }

    /// The SF Symbol shown on macOS, or nil when the icon is drawn from its paths.
    public var symbol: String? {
        guard let sf = paths.sf, !sf.isEmpty else { return nil }
        return sf
    }

    /// The parsed path data, parsed once.
    public var shape: ParsedPaths {
        Icon.parsed[self] ?? ParsedPaths()
    }

    private static let parsed: [Icon: ParsedPaths] = Dictionary(
        uniqueKeysWithValues: allCases.map { ($0, ParsedPaths($0.paths)) })
}

/// The glyphs of ui-spec 3.9, by their names in `[glyphs]`: 12 x 12, always drawn from path
/// data, so a state looks the same on every platform.
public enum Glyph: String, CaseIterable, Hashable, Sendable {
    case check
    case clock
    case cross
    case dash
    case diamondDot = "diamond_dot"
    case diamondFilled = "diamond_filled"
    case dot
    case halfRing = "half_ring"
    case ringDot = "ring_dot"
    case spinner
    case todoPending = "todo_pending"
    case todoProgress = "todo_progress"
    /// A diff line continues on the next row (ui-spec 5.23).
    case wrap
    /// The Agents tab's icon at 12: a node above two, joined (ui-spec 6.1.6).
    case agents

    /// The token entry.
    public var paths: IconPaths {
        Tokens.glyphs[rawValue] ?? IconPaths(sf: nil, stroke: nil, fill: nil)
    }

    /// The parsed path data, parsed once.
    public var shape: ParsedPaths {
        Glyph.parsed[self] ?? ParsedPaths()
    }

    private static let parsed: [Glyph: ParsedPaths] = Dictionary(
        uniqueKeysWithValues: allCases.map { ($0, ParsedPaths($0.paths)) })
}

/// One command of the path data: absolute moves, lines and cubic curves, and closing.
public enum PathCommand: Hashable, Sendable {
    case move(CGPoint)
    case line(CGPoint)
    /// Two control points, then the end point.
    case curve(CGPoint, CGPoint, CGPoint)
    case close

    /// The points the command names.
    public var points: [CGPoint] {
        switch self {
        case .move(let p), .line(let p): [p]
        case .curve(let c1, let c2, let p): [c1, c2, p]
        case .close: []
        }
    }
}

/// The stroked and the filled part of an icon or glyph, parsed.
public struct ParsedPaths: Hashable, Sendable {
    /// Drawn 1.5 wide (on the icon's grid) in the current colour, with no fill.
    public var stroke: [PathCommand]
    /// Filled with the current colour.
    public var fill: [PathCommand]
    /// False when a path of the token entry did not parse.
    public var isValid: Bool

    public init(stroke: [PathCommand] = [], fill: [PathCommand] = [], isValid: Bool = true) {
        self.stroke = stroke
        self.fill = fill
        self.isValid = isValid
    }

    /// Parses both paths of a token entry.
    public init(_ paths: IconPaths) {
        let stroke = paths.stroke.map { PathData.parse($0) }
        let fill = paths.fill.map { PathData.parse($0) }
        let strokeValid = stroke.map { $0 != nil } ?? true
        let fillValid = fill.map { $0 != nil } ?? true
        self.init(
            stroke: stroke.flatMap { $0 } ?? [], fill: fill.flatMap { $0 } ?? [],
            isValid: strokeValid && fillValid)
    }
}

/// The path data of ui-spec 3.9: SVG path data with absolute `M x y`, `L x y`,
/// `C x1 y1 x2 y2 x y` and `Z` only.
public enum PathData {
    /// The commands of `data`, or nil when it holds anything else (another command, a
    /// relative command, a missing or extra number). As in SVG, numbers after a command's
    /// own repeat it, and pairs after a move are lines.
    public static func parse(_ data: String) -> [PathCommand]? {
        guard let tokens = tokenize(data) else { return nil }
        var commands: [PathCommand] = []
        var i = 0
        var numbers: [Double] = []
        func takeNumbers() {
            numbers.removeAll()
            while i < tokens.count, case .number(let n) = tokens[i] {
                numbers.append(n)
                i += 1
            }
        }
        func point(_ k: Int) -> CGPoint { CGPoint(x: numbers[k], y: numbers[k + 1]) }
        while i < tokens.count {
            guard case .command(let c) = tokens[i] else { return nil }
            i += 1
            takeNumbers()
            switch c {
            case "M", "L":
                guard !numbers.isEmpty, numbers.count.isMultiple(of: 2) else { return nil }
                commands.append(c == "M" ? .move(point(0)) : .line(point(0)))
                for k in stride(from: 2, to: numbers.count, by: 2) {
                    commands.append(.line(point(k)))
                }
            case "C":
                guard !numbers.isEmpty, numbers.count.isMultiple(of: 6) else { return nil }
                for k in stride(from: 0, to: numbers.count, by: 6) {
                    commands.append(.curve(point(k), point(k + 2), point(k + 4)))
                }
            case "Z":
                guard numbers.isEmpty else { return nil }
                commands.append(.close)
            default:
                return nil
            }
        }
        guard case .move = commands.first else { return nil }
        return commands
    }

    /// The path of `commands` drawn `scale` times larger, its grid's origin at `origin`.
    public static func path(_ commands: [PathCommand], scale: CGFloat, origin: CGPoint) -> Path {
        func at(_ p: CGPoint) -> CGPoint {
            CGPoint(x: origin.x + p.x * scale, y: origin.y + p.y * scale)
        }
        var path = Path()
        for command in commands {
            switch command {
            case .move(let p): path.move(to: at(p))
            case .line(let p): path.addLine(to: at(p))
            case .curve(let c1, let c2, let p):
                path.addCurve(to: at(p), control1: at(c1), control2: at(c2))
            case .close: path.closeSubpath()
            }
        }
        return path
    }

    private enum Token {
        case command(Character)
        case number(Double)
    }

    private static func tokenize(_ data: String) -> [Token]? {
        var tokens: [Token] = []
        var number = ""
        func flush() -> Bool {
            guard !number.isEmpty else { return true }
            guard let n = Double(number) else { return false }
            tokens.append(.number(n))
            number = ""
            return true
        }
        for ch in data {
            switch ch {
            case "M", "L", "C", "Z":
                guard flush() else { return nil }
                tokens.append(.command(ch))
            case "0"..."9", ".":
                number.append(ch)
            case "-", "+":
                guard flush() else { return nil }
                number.append(ch)
            case " ", ",", "\n", "\t":
                guard flush() else { return nil }
            default:
                return nil
            }
        }
        guard flush() else { return nil }
        return tokens
    }
}

/// Path data on a square grid (16 for icons, 12 for glyphs), centred and scaled to fit the
/// frame it is given.
public struct GridShape: Shape {
    public var commands: [PathCommand]
    public var grid: CGFloat

    public init(_ commands: [PathCommand], grid: CGFloat) {
        self.commands = commands
        self.grid = grid
    }

    public func path(in rect: CGRect) -> Path {
        let scale = min(rect.width, rect.height) / grid
        let origin = CGPoint(x: rect.midX - grid * scale / 2, y: rect.midY - grid * scale / 2)
        return PathData.path(commands, scale: scale, origin: origin)
    }
}

/// Parsed paths drawn in the current foreground style: the stroke 1.5 wide on the grid,
/// with round caps and joins, and the fill.
struct PathIcon: View {
    let paths: ParsedPaths
    let grid: CGFloat
    let side: CGFloat

    var body: some View {
        ZStack {
            if !paths.stroke.isEmpty {
                GridShape(paths.stroke, grid: grid)
                    .stroke(
                        style: StrokeStyle(
                            lineWidth: Tokens.Stroke.icon * side / grid, lineCap: .round,
                            lineJoin: .round))
            }
            if !paths.fill.isEmpty {
                GridShape(paths.fill, grid: grid).fill()
            }
        }
        .frame(width: side, height: side)
    }
}

/// The sizes an icon is drawn at (3.6): 12 beside small text and in chips, 14 for small
/// icons, 16 by default, 20 for large ones. They grow with the text size.
public enum IconSize: Hashable, Sendable {
    case mini
    case small
    case regular
    case large

    /// The size in points at a text scale of 100 %.
    public var points: CGFloat {
        switch self {
        case .mini: Tokens.Size.fixed.statusGlyph
        case .small: Tokens.Size.fixed.iconSm
        case .regular: Tokens.Size.fixed.icon
        case .large: Tokens.Size.fixed.iconLg
        }
    }
}

/// An icon of the set: the SF Symbol at the icon's size (weight regular, scale medium), or
/// the path drawing for the icons without one. It takes the colour of the text it sits
/// with, and is hidden from assistive technology, since an icon only repeats a label or
/// sits in a control that has the name.
public struct LowIcon: View {
    let icon: Icon
    let size: IconSize
    @Environment(\.look) private var look

    public init(_ icon: Icon, size: IconSize = .regular) {
        self.icon = icon
        self.size = size
    }

    /// The icon of a name in `[icons]`, or nil when the set has no such icon.
    public init?(name: String, size: IconSize = .regular) {
        guard let icon = Icon(rawValue: name) else { return nil }
        self.init(icon, size: size)
    }

    public var body: some View {
        let side = look.scaled(size.points)
        Group {
            if let symbol = icon.symbol {
                Image(systemName: symbol)
                    .font(.system(size: side, weight: .regular))
                    .imageScale(.medium)
            } else {
                PathIcon(paths: icon.shape, grid: 16, side: side)
            }
        }
        .frame(width: side, height: side)
        .accessibilityHidden(true)
    }
}

/// The sizes a glyph is drawn at: 12 in rows and chips (5.9), 14 in the chat status line,
/// 16 in buttons and large states.
public enum GlyphSize: Hashable, Sendable {
    case regular
    case statusLine
    case large

    /// The size in points at a text scale of 100 %.
    public var points: CGFloat {
        switch self {
        case .regular: Tokens.Size.fixed.statusGlyph
        case .statusLine: Tokens.Size.fixed.iconSm
        case .large: Tokens.Size.fixed.icon
        }
    }
}

/// A glyph of `[glyphs]`, always drawn from its paths, in the current foreground style.
public struct LowGlyph: View {
    let glyph: Glyph
    let size: GlyphSize
    @Environment(\.look) private var look

    public init(_ glyph: Glyph, size: GlyphSize = .regular) {
        self.glyph = glyph
        self.size = size
    }

    public var body: some View {
        PathIcon(paths: glyph.shape, grid: 12, side: look.scaled(size.points))
            .accessibilityHidden(true)
    }
}
