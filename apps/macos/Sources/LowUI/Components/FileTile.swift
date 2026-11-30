import CoreGraphics
import LowProtocol
import SwiftUI

/// What an attached file's tile is doing (ui-spec 5.26).
public enum FileTileState: Hashable, Sendable {
    /// Being read; `progress` is the share done where a count exists.
    case reading(progress: Double?)
    /// Ready to go as its facts say.
    case ready
    /// It waits for a choice (the choice row says which).
    case choice
    /// It cannot go as it is.
    case refused
}

/// The words of a file as a screen reader says them: an en dash between numbers becomes
/// "to", the middle dot a comma, `≈` "about" (as `low_view::attach::spoken`).
public func spokenFileWords(_ words: String) -> String {
    words.replacingOccurrences(of: "–", with: " to ")
        .replacingOccurrences(of: " · ", with: ", ")
        .replacingOccurrences(of: "≈ ", with: "about ")
}

/// The composer's tile of an attached file (ui-spec 5.26): 48 [40] high, its text plus 84
/// wide within 160 and 240; a well of 40 [32] with the file's picture or icon; its name and
/// its facts; a close button that is always drawn, so nothing shifts. A tile that waits
/// for a choice has an `alert` glyph before its short reason, one that cannot go an `error`
/// glyph, its name muted. The outline never changes with the state.
///
///     FileTile(name: "report.pdf", facts: plan.facts, kind: .pdf, onOpen: preview,
///              onRemove: remove)
public struct FileTile: View {
    let name: String
    let facts: String
    let kind: AttachKind
    let thumb: CGImage?
    let state: FileTileState
    let short: String?
    let tooltip: String?
    let onOpen: () -> Void
    let onRemove: () -> Void
    /// The tray's focus, when it moves focus between its tiles itself.
    var focus: FocusState<Int?>.Binding?
    var focusID = 0
    @Environment(\.look) private var look

    public init(
        name: String, facts: String, kind: AttachKind, thumb: CGImage? = nil,
        state: FileTileState = .ready, short: String? = nil, tooltip: String? = nil,
        onOpen: @escaping () -> Void = {}, onRemove: @escaping () -> Void = {}
    ) {
        self.name = name
        self.facts = facts
        self.kind = kind
        self.thumb = thumb
        self.state = state
        self.short = short
        self.tooltip = tooltip
        self.onOpen = onOpen
        self.onRemove = onRemove
    }

    /// The line under the name in this state.
    public var line: String {
        switch state {
        case .reading: facts.isEmpty ? "Reading…" : facts
        case .choice, .refused: short ?? facts
        case .ready: facts
        }
    }

    public var body: some View {
        let f = look.fixed
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        HStack(spacing: Tokens.Space.sp8) {
            Button(action: onOpen) {
                Interactive { state in tile(state) }
            }
            .modifier(TileFocus(focus: focus, id: focusID))
            .focusEffectDisabled()
            .activatesOnEnter(onOpen)
            .help(tooltip ?? name)
            .accessibility(
                A11yDescriptor(.button, A11y.fileTile(name), value: spokenFileWords(line)))
            IconButton(.close, name: A11y.removeFile(name), size: .small, action: onRemove)
                .padding(.trailing, (look.size.fileTile - look.size.fileWell) / 2)
        }
        .frame(minWidth: f.fileTileMin, maxWidth: f.fileTileMax, alignment: .leading)
        .frame(height: look.size.fileTile)
        .fixedSize(horizontal: true, vertical: false)
        .background(shape.fill(look.color(.surface)))
        .overlay(shape.strokeBorder(look.color(.borderSubtle), lineWidth: Tokens.Stroke.hairline))
        .overlay(alignment: .bottom) { progressBar }
    }

    private func tile(_ s: ControlState) -> some View {
        let inset = (look.size.fileTile - look.size.fileWell) / 2
        return HStack(spacing: Tokens.Space.sp8) {
            FileWell(
                kind: kind, thumb: thumb, side: look.size.fileWell,
                disabled: state == .refused, reading: isReading)
            VStack(alignment: .leading, spacing: 2) {
                Text(name)
                    .lowFont(.uiMedium)
                    .foregroundStyle(look.color(state == .refused ? .textMuted : .text))
                    .lineLimit(1)
                    .truncationMode(.middle)
                HStack(spacing: Tokens.Space.sp4) {
                    if state == .choice {
                        LowIcon(.alert, size: .mini).foregroundStyle(look.color(.warning))
                    } else if state == .refused {
                        LowIcon(.error, size: .mini).foregroundStyle(look.color(.error))
                    }
                    // The token part is last and never cut; the first parts give way.
                    let parts = FileTile.split(line)
                    let colour = look.color(
                        state == .choice || state == .refused ? .text : .textMuted)
                    HStack(spacing: 0) {
                        Text(parts.lead)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if let tokens = parts.tokens {
                            Text(tokens).lineLimit(1).fixedSize()
                        }
                    }
                    .lowFont(.small)
                    .monospacedDigit()
                    .foregroundStyle(colour)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.leading, inset)
        .frame(maxHeight: .infinity)
        .contentShape(Rectangle())
        .background(s.isHovered ? look.layer(.hover) : Color.clear)
        .focusRing(s.isFocused, corner: Tokens.Radius.md)
    }

    /// The tile with the tray's focus, which moves between tiles with the arrow keys.
    func focus(_ binding: FocusState<Int?>.Binding, id: Int) -> FileTile {
        var tile = self
        tile.focus = binding
        tile.focusID = id
        return tile
    }

    /// A facts line split before its token part ("1456 × 819 · 412 KB", " · ≈ 1.6K tok").
    static func split(_ line: String) -> (lead: String, tokens: String?) {
        guard line.hasSuffix(" tok"), let cut = line.range(of: " · ", options: .backwards)
        else { return (line, nil) }
        return (String(line[..<cut.lowerBound]), String(line[cut.lowerBound...]))
    }

    private var isReading: Bool {
        if case .reading = state { return true }
        return false
    }

    @ViewBuilder private var progressBar: some View {
        if case .reading(let progress?) = state {
            GeometryReader { g in
                let inner = max(0, g.size.width - 2 * Tokens.Radius.md)
                ZStack(alignment: .leading) {
                    Rectangle().fill(look.color(.border))
                    Rectangle().fill(look.color(.accent))
                        .frame(width: inner * min(max(progress, 0), 1))
                }
                .frame(width: inner, height: 2)
                .position(x: g.size.width / 2, y: g.size.height - 1)
            }
            .accessibilityHidden(true)
        }
    }
}

/// A sent file's card in the transcript (ui-spec 5.26, 7.8): 56 [48] high, 280 wide, the
/// well 8 from its edges, its name and the facts with the form it was sent in; no tokens.
/// A file that is gone opens nothing and says why.
public struct FileCardView: View {
    let card: FileCard
    let thumb: CGImage?
    let onOpen: () -> Void
    @Environment(\.look) private var look

    public init(_ card: FileCard, thumb: CGImage? = nil, onOpen: @escaping () -> Void = {}) {
        self.card = card
        self.thumb = thumb
        self.onOpen = onOpen
    }

    private var gone: Bool { card.state != nil && card.state != .unknown }

    /// The line under the name: the facts, or why it is gone.
    public var line: String {
        switch card.state {
        case .removed: "Removed"
        case .missing: "No longer on this computer"
        case .unknown, nil: card.facts
        }
    }

    public var body: some View {
        Button(action: onOpen) {
            Interactive { state in content(state) }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(onOpen)
        .disabled(gone)
        .help(card.name)
        .accessibility(
            A11yDescriptor(
                .button, A11y.fileTile(card.name), value: spokenFileWords(line),
                state: gone ? .disabled : []))
    }

    private func content(_ s: ControlState) -> some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        return HStack(spacing: Tokens.Space.sp8) {
            FileWell(
                kind: card.kind, thumb: gone ? nil : thumb, side: look.size.fileWell,
                disabled: gone, reading: false)
            VStack(alignment: .leading, spacing: 2) {
                Text(card.name)
                    .lowFont(.uiMedium)
                    .foregroundStyle(look.color(gone ? .textMuted : .text))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(line)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.Space.sp8)
        .frame(width: look.fixed.fileCardW, height: look.size.fileCard)
        .background(shape.fill(look.color(.surface)))
        .background(s.isHovered && !gone ? look.layer(.hover) : Color.clear)
        .clipShape(shape)
        .overlay(
            shape.strokeBorder(
                look.color(s.isHovered && !gone ? .borderStrong : .borderSubtle),
                lineWidth: Tokens.Stroke.hairline)
        )
        .focusRing(s.isFocused, corner: Tokens.Radius.md)
    }
}

/// The well of a tile or a card: the picture scaled to fill and clipped, else the kind's
/// icon at 16 in `text_muted` (`text_disabled` for a file that cannot go or is gone).
struct FileWell: View {
    let kind: AttachKind
    let thumb: CGImage?
    let side: CGFloat
    let disabled: Bool
    let reading: Bool
    @Environment(\.look) private var look

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
        ZStack {
            shape.fill(look.color(.background))
            if reading {
                shape.fill(look.layer(.hover)).padding(4)
            } else if let thumb, kind == .pdf {
                // A PDF's first page: scaled to fit, on white, with a hairline.
                ZStack {
                    shape.fill(Color.white)
                    Image(decorative: thumb, scale: 1)
                        .resizable()
                        .scaledToFit()
                        .padding(2)
                }
                .frame(width: side, height: side)
                .clipShape(shape)
                .overlay(
                    shape.strokeBorder(
                        look.color(.borderSubtle), lineWidth: Tokens.Stroke.hairline))
            } else if let thumb {
                Image(decorative: thumb, scale: 1)
                    .resizable()
                    .scaledToFill()
                    .frame(width: side, height: side)
                    .clipShape(shape)
            } else {
                LowIcon(kind == .image ? .image : .file)
                    .foregroundStyle(look.color(disabled ? .textDisabled : .textMuted))
            }
        }
        .frame(width: side, height: side)
        .accessibilityHidden(true)
    }
}

/// A tile's focus: the tray's own when it moves focus between its tiles, else the button's
/// (`OwnFocus`). Either way the label draws the ring for the button's own focus only.
struct TileFocus: ViewModifier {
    let focus: FocusState<Int?>.Binding?
    let id: Int

    func body(content: Content) -> some View {
        if let focus {
            content
                .buttonStyle(PressReporting())
                .focusable(interactions: .activate)
                .focused(focus, equals: id)
                .environment(\.controlFocused, focus.wrappedValue == id)
        } else {
            content.pressReporting()
        }
    }
}
