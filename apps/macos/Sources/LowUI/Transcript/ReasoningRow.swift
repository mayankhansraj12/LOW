import LowModels
import LowProtocol
import SwiftUI

/// A row of the transcript that opens and closes (5.19, 5.20): a button the height of a
/// tool row whose hover layer reaches 6 beyond the column on both sides. A click, Enter or
/// Space toggles it inside the `base_ms` animation, so what opens reveals (`.reveal`) and
/// the rows below move with it (1.7 #4); the user acts on a row in view, so nothing above
/// the reading anchor moves. Other ways of opening (Ctrl+O, Ctrl+T) change it at once.
struct TranscriptDisclosureRow<Label: View>: View {
    let descriptor: A11yDescriptor
    let height: CGFloat
    let action: () -> Void
    let label: Label
    @Environment(\.look) private var look

    init(
        _ descriptor: A11yDescriptor, height: CGFloat, action: @escaping () -> Void,
        @ViewBuilder label: () -> Label
    ) {
        self.descriptor = descriptor
        self.height = height
        self.action = action
        self.label = label()
    }

    /// How far the hover layer reaches past the column (5.20).
    static var reach: CGFloat { Tokens.Space.sp6 }

    var body: some View {
        let action = self.action
        let animation = look.animation(.base)
        let animated = { withAnimation(animation) { action() } }
        return Button(action: animated) {
            Interactive { state in
                label
                    .frame(maxWidth: .infinity, minHeight: height, alignment: .leading)
                    .padding(.horizontal, Self.reach)
                    .contentShape(Rectangle())
                    .rowChrome(state)
                    .padding(.horizontal, -Self.reach)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(animated)
        .accessibility(descriptor)
    }
}

/// A reasoning row (5.19, level 4 of 5.20): the `thought` icon and a label in `small`, both
/// `quiet`, then a chevron. "Thinking · 96 words" while it streams; afterwards "Thought
/// 14 s" when the time is known, else "Thought · 96 words". Open, the text is below it in
/// `small` 12 / 16, upright, `quiet`, behind a 2 pt `border_subtle` line, 14 from it; while
/// it streams, only its last 8 lines show.
struct ReasoningRow: View {
    let model: TranscriptModel
    let cell: CellModel
    @Environment(\.look) private var look
    @Environment(\.tracePulled) private var pulled

    /// The row's label.
    static func label(streaming: Bool, words: Int, elapsedMs: Int?) -> String {
        if streaming { return "Thinking · " + TranscriptFormat.words(words) }
        guard let ms = elapsedMs else { return "Thought · " + TranscriptFormat.words(words) }
        return "Thought " + seconds(ms)
    }

    /// How long it thought: whole seconds below a minute (`14 s`), then `1:05`.
    static func seconds(_ ms: Int) -> String {
        let secs = max(1, Int((Double(ms) / 1000).rounded()))
        return secs < 60 ? "\(secs) s" : TranscriptFormat.elapsed(Double(secs))
    }

    /// The text's line height (`small`, 12 / 16).
    static func lineHeight(_ look: Look) -> CGFloat { look.lineHeight(.small) }

    var body: some View {
        let open = model.isOpen(cell)
        VStack(alignment: .leading, spacing: 0) {
            TranscriptDisclosureRow(
                TranscriptA11y.reasoning(words: cell.shownWords, isOpen: open),
                height: look.size.toolRow, action: { model.toggle(cell) }
            ) {
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(.thought, size: .mini)
                    Text(
                        ReasoningRow.label(
                            streaming: cell.streaming, words: cell.shownWords,
                            elapsedMs: cell.elapsedMs)
                    )
                    .lowFont(.small)
                    .lineLimit(1)
                    DisclosureChevron(isOpen: open, inherit: true)
                }
                // In a hovered step, the trace lifts (1.7 #20).
                .foregroundStyle(look.color(pulled ? .textMuted : .quiet))
            }
            if open {
                ReasoningText(cell: cell).transition(.reveal)
            }
        }
    }
}

/// The open reasoning's text.
struct ReasoningText: View {
    let cell: CellModel
    @Environment(\.look) private var look

    var body: some View {
        let _ = cell.displayVersion
        let line = ReasoningRow.lineHeight(look)
        let natural = Look.naturalLineHeight(.small, size: look.fontSize(.small), weight: nil)
        Text(cell.text)
            .font(look.font(.small))
            .lineSpacing(max(0, line - natural))
            .foregroundStyle(look.color(.quiet))
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .frame(
                maxHeight: cell.streaming ? line * CGFloat(Tokens.Limits.reasoningLiveLines) : nil,
                alignment: .bottom
            )
            .clipped()
            .textSelection(.enabled)
            .padding(.leading, ReasoningText.inset + Tokens.Stroke.focus)
            .overlay(alignment: .leading) {
                Rectangle().fill(look.color(.borderSubtle)).frame(width: Tokens.Stroke.focus)
            }
            // The line stands under the middle of the row's icon.
            .padding(.leading, (look.fixed.statusGlyph - Tokens.Stroke.focus) / 2)
            .accessibilityElement(children: .combine)
    }

    /// The text starts 14 from its line (5.19).
    static let inset: CGFloat = 14
}
