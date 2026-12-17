import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// A message's markdown as it is drawn (ui-spec 5.19): the host's blocks cut into segments.
///
/// Paragraphs and headings in a row are one text, so a selection can span them; the gaps
/// between them are short lines of their own height, since SwiftUI's `Text` keeps no
/// paragraph spacing. List items and quotes are segments of their own: `Text` has no
/// hanging indent and no rule beside its lines, so a list item that wraps would start its
/// next line under the marker, and a quote would lose its line.
public enum MarkdownSegment: Hashable, Sendable {
    case prose(MarkdownProse)
    /// List items in a row, 20 of indent a level, 4 apart.
    case list([MarkdownListItem])
    /// Quoted paragraphs in a row, behind a 2 pt `border_strong` line.
    case quote(AttributedString)
    case code(MarkdownCode)
    case table(MarkdownTable)
    /// A `border_subtle` line.
    case rule
}

public struct MarkdownProse: Hashable, Sendable {
    public var text: AttributedString
    /// It starts with a heading, which has 16 above it.
    public var startsWithHeading: Bool
    /// It ends with a heading, which has 6 below it.
    public var endsWithHeading: Bool
}

public struct MarkdownListItem: Hashable, Sendable {
    /// 0 at the top.
    public var depth: Int
    /// `•` or `3.`, drawn in `text_muted`.
    public var marker: String
    public var text: AttributedString
}

public struct MarkdownCode: Hashable, Sendable {
    /// The block's index in the message: the "Show all" state is kept by it.
    public var block: Int
    /// The fence's language, or empty.
    public var lang: String
    /// The code as typed, for Copy.
    public var source: String
    /// The code in `code` type, coloured by syntax class when it may be, comments italic.
    public var text: AttributedString
    public var lines: Int
    /// Its syntax classes are drawn (5.22: a complete block of at most 400 lines, not in
    /// low-memory mode).
    public var colored: Bool
}

public struct MarkdownTable: Hashable, Sendable {
    public var rows: [MarkdownTableRow]
}

public struct MarkdownTableRow: Hashable, Sendable {
    public var header: Bool
    public var cells: [AttributedString]
}

/// Turns blocks into segments in a look. Pure, and on any thread: the tests read its
/// output, and a fetched page is cut off the main thread (`DrawnMarkdown.prepare`).
public struct MarkdownRenderer: Sendable {
    public let look: Look

    public init(look: Look) {
        self.look = look
    }

    /// Prose segments end at a block boundary past this many characters, so a long reply
    /// that streams lays out again only its tail.
    public static let proseLimit = 4000

    /// The segments of a message. `streaming`: its last block may still grow, so it is not
    /// coloured yet.
    public func segments(_ blocks: [Block], streaming: Bool = false) -> [MarkdownSegment] {
        var out: [MarkdownSegment] = []
        var prose: [Block] = []
        var items: [MarkdownListItem] = []
        var quote: [Block] = []
        var rows: [MarkdownTableRow] = []
        func flush() {
            if !prose.isEmpty { out.append(.prose(self.prose(prose))) }
            if !items.isEmpty { out.append(.list(items)) }
            if !quote.isEmpty { out.append(.quote(self.quote(quote))) }
            if !rows.isEmpty { out.append(.table(MarkdownTable(rows: rows))) }
            prose = []
            items = []
            quote = []
            rows = []
        }
        var proseCount = 0
        for (index, block) in blocks.enumerated() {
            switch block.kind {
            case .paragraph, .heading, .unknown:
                if prose.isEmpty { flush() }
                if !prose.isEmpty && proseCount + block.plainText.count > Self.proseLimit {
                    flush()
                }
                if prose.isEmpty { proseCount = 0 }
                prose.append(block)
                proseCount += block.plainText.count
            case .item(let depth, let marker):
                if items.isEmpty { flush() }
                items.append(
                    MarkdownListItem(
                        depth: depth, marker: marker,
                        text: inline(block.spans, role: .body, color: .assistant)))
            case .quote:
                if quote.isEmpty { flush() }
                quote.append(block)
            case .row(let header, let cells):
                if rows.isEmpty { flush() }
                rows.append(
                    MarkdownTableRow(
                        header: header,
                        cells: cells.map {
                            inline(
                                $0, role: header ? .bodyStrong : .body,
                                color: header ? .textStrong : .assistant)
                        }))
            case .code(let lang):
                flush()
                let open = streaming && index == blocks.count - 1
                out.append(.code(code(block, index: index, lang: lang, complete: !open)))
            case .rule:
                flush()
                out.append(.rule)
            }
        }
        flush()
        return out
    }

    /// The space between two segments: 16 above a heading and 6 below it, 12 around a
    /// rule, else the 10 between the elements of a message.
    public func gap(after previous: MarkdownSegment, before next: MarkdownSegment) -> CGFloat {
        if case .rule = previous { return Tokens.Space.sp12 }
        if case .rule = next { return Tokens.Space.sp12 }
        if case .prose(let p) = next, p.startsWithHeading { return Tokens.Space.sp16 }
        if case .prose(let p) = previous, p.endsWithHeading { return Tokens.Space.sp6 }
        return MarkdownRenderer.paragraphGap
    }

    /// Between paragraphs and the other elements of one message (5.19).
    static let paragraphGap: CGFloat = 10

    /// Half the body's line spacing: a text segment has it above and below its lines, so
    /// that like a line box of `body_line` its gaps count from the box, not the glyphs.
    static func halfLeading(_ look: Look) -> CGFloat {
        look.lineSpacing(.body) / 2
    }
    /// Between list items (5.19).
    static let itemGap: CGFloat = Tokens.Space.sp4
    /// Indent per list level (5.19).
    static let listIndent: CGFloat = Tokens.Space.sp20
    /// Between a quote's line and its text (5.19).
    static let quotePad: CGFloat = Tokens.Space.sp12

    // MARK: Prose

    private func prose(_ blocks: [Block]) -> MarkdownProse {
        var text = AttributedString()
        for (i, block) in blocks.enumerated() {
            if i > 0 {
                let gap: CGFloat =
                    isHeading(block)
                    ? Tokens.Space.sp16
                    : isHeading(blocks[i - 1]) ? Tokens.Space.sp6 : MarkdownRenderer.paragraphGap
                text += lineBreak() + spacer(gap)
            }
            switch block.kind {
            case .heading(let level):
                let role: TypeRole = level == 1 ? .heading : level == 2 ? .subheading : .bodyStrong
                text += inline(block.spans, role: role, color: .textStrong)
            default:
                text += inline(block.spans, role: .body, color: .assistant)
            }
        }
        return MarkdownProse(
            text: text, startsWithHeading: blocks.first.map(isHeading) ?? false,
            endsWithHeading: blocks.last.map(isHeading) ?? false)
    }

    private func isHeading(_ block: Block) -> Bool {
        if case .heading = block.kind { return true }
        return false
    }

    private func quote(_ blocks: [Block]) -> AttributedString {
        var text = AttributedString()
        for (i, block) in blocks.enumerated() {
            if i > 0 { text += lineBreak() + spacer(MarkdownRenderer.paragraphGap) }
            text += inline(block.spans, role: .body, color: .textMuted, italic: true)
        }
        return text
    }

    /// The end of a line, in the body font so it adds no height of its own.
    private func lineBreak() -> AttributedString {
        var s = AttributedString("\n")
        s.font = look.font(.body)
        return s
    }

    /// An empty line as high as `gap` less the body's line spacing, so the text after it
    /// starts `gap` below the line before (5.19's spacing between paragraphs).
    func spacer(_ gap: CGFloat) -> AttributedString {
        var s = AttributedString("\n")
        s.font = .system(size: spacerSize(gap))
        return s
    }

    /// The point size whose line is `gap` less the body's line spacing high.
    func spacerSize(_ gap: CGFloat) -> CGFloat {
        let height = max(1, gap - look.lineSpacing(.body))
        let perPoint = Look.naturalLineHeight(.body, size: 100, weight: nil) / 100
        return max(0.5, height / perPoint)
    }

    // MARK: Inline

    /// Spans in a step of the type scale and a colour: bold in weight 600 and
    /// `text_strong`, italic, inline code in `code` type and colour on `surface`, links in
    /// `accent`, references as neutral chips in `code_small`, strike-through with a line
    /// (5.19).
    public func inline(
        _ spans: [Span], role: TypeRole, color: ColorRole, italic: Bool = false
    ) -> AttributedString {
        var out = AttributedString()
        for span in spans {
            var part = AttributedString(span.t)
            let bold = span.s.contains(.bold)
            var font: Font
            if span.s.contains(.code) {
                font = look.font(.code, weight: bold ? .semibold : nil)
                part.foregroundColor = look.color(.code)
                part.backgroundColor = look.color(.surface)
            } else {
                font = look.font(role, weight: bold ? .semibold : nil)
                part.foregroundColor = look.color(bold ? .textStrong : color)
            }
            if italic || span.s.contains(.italic) { font = font.italic() }
            part.font = font
            if span.s.contains(.strike) { part.strikethroughStyle = .single }
            if span.s.contains(.ref), let href = span.href, let url = Self.linkURL(href) {
                // A reference chip (F5-06): neutral, in `code_small` on the `control` fill;
                // a click goes to the block or the file, in the window.
                part.link = url
                part.font = look.font(.codeSmall)
                part.foregroundColor = look.color(.text)
                part.backgroundColor = look.color(.control)
                part.underlineStyle = Text.LineStyle?.none
            } else if let href = span.href, let url = Self.linkURL(href) {
                part.link = url
                part.foregroundColor = look.color(.accent)
            } else if span.s.contains(.link) {
                part.foregroundColor = look.color(.accent)
            }
            out += part
        }
        return out
    }

    /// A link's URL: the destination as it is when it reads as a URL, else with what a URL
    /// cannot hold (spaces, brackets, letters outside ASCII) percent-encoded, so a link to
    /// `out/my clip.mp4` is still a link; the transcript decodes it once when it opens.
    public static func linkURL(_ href: String) -> URL? {
        if let url = URL(string: href) { return url }
        // Escapes already in it stay; a lone `%` is encoded too when that is what fails.
        for allowed in [linkCharacters, linkCharacters.subtracting(["%"])] {
            if let encoded = href.addingPercentEncoding(withAllowedCharacters: allowed),
                let url = URL(string: encoded)
            {
                return url
            }
        }
        return nil
    }

    /// What a link keeps as it is: RFC 3986's unreserved and reserved characters, and `%`.
    private static let linkCharacters = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
            + "-._~:/?#@!$&'()*+,;=%")

    // MARK: Code

    private func code(_ block: Block, index: Int, lang: String, complete: Bool) -> MarkdownCode {
        let source = block.plainText
        let lines =
            source.isEmpty
            ? 0 : source.split(separator: "\n", omittingEmptySubsequences: false).count
        let colored =
            complete && !look.lowMemory && lines <= Tokens.Limits.highlightMaxLines
            && block.spans.contains { $0.c != nil }
        var text = AttributedString()
        for span in block.spans {
            var part = AttributedString(span.t)
            // Comments are italic (3.3).
            let comment = colored && span.c == .comment
            part.font = comment ? look.font(.code).italic() : look.font(.code)
            part.foregroundColor = look.color(colored ? MarkdownRenderer.role(span.c) : .code)
            text += part
        }
        return MarkdownCode(
            block: index, lang: lang, source: source, text: text, lines: lines, colored: colored)
    }

    /// The colour role of a syntax class (`[syntax]`, 3.3); plain code is `code`. The host
    /// classes code with `low_view::highlight`; the app has no lexer of its own.
    public static func role(_ tok: Tok?) -> ColorRole {
        guard let tok, tok != .unknown, let name = Tokens.syntax[tok.rawValue],
            let role = ColorRole(rawValue: name)
        else { return .code }
        return role
    }

    /// The first `count` lines of a code block's text.
    static func head(_ text: AttributedString, lines count: Int) -> AttributedString {
        var seen = 0
        var index = text.startIndex
        while index < text.endIndex {
            if text.characters[index] == "\n" {
                seen += 1
                if seen == count { return AttributedString(text[text.startIndex..<index]) }
            }
            index = text.characters.index(after: index)
        }
        return text
    }
}
