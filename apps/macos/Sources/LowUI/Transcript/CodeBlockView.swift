import LowModels
import LowProtocol
import SwiftUI

/// A code block (ui-spec 5.22): a card with a bar (the language in `micro` `text_muted`,
/// a small `copy` button), the code in `code` type, padded 10 x 12, scrolling sideways.
/// More than 40 lines: the first 24, then a foot with "Show all 132 lines".
struct CodeBlockView: View {
    let model: TranscriptModel
    let cell: CellModel
    let code: MarkdownCode
    /// The message streams and this block ends it.
    let caret: Bool
    @State private var copied = false
    @Environment(\.look) private var look

    /// The body is padded 10 x 12 (5.22).
    static let bodyPadding: CGFloat = 10

    /// Whether a block of `lines` shows only its head until "Show all".
    static func isLong(_ lines: Int) -> Bool {
        lines > Tokens.Limits.codeBlockLines
    }

    /// "Show all 132 lines".
    static func showAll(_ lines: Int) -> String {
        "Show all \(TranscriptFormat.count(lines)) lines"
    }

    var body: some View {
        let cut = CodeBlockView.isLong(code.lines) && !cell.expandedCode.contains(code.block)
        let text =
            cut ? MarkdownRenderer.head(code.text, lines: Tokens.Limits.codeBlockHead) : code.text
        Card {
            HStack(spacing: Tokens.Space.sp8) {
                Text(code.lang)
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                Spacer(minLength: 0)
                IconButton(
                    copied ? .check : .copy,
                    name: copied ? TranscriptA11y.copied : TranscriptA11y.copyCode, size: .small
                ) {
                    model.copy(code.source)
                    copied = true
                    Task {
                        try? await Task.sleep(for: .milliseconds(Tokens.Motion.copiedMs))
                        copied = false
                    }
                }
            }
            .padding(.leading, Tokens.Space.sp12)
            .padding(.trailing, Tokens.Space.sp4)
            .frame(height: look.scaled(28))
            CardDivider()
            SidewaysScroll {
                (caret && !cut ? StreamCaret.after(text, look) : Text(text))
                    .lowFont(.code)
                    .fixedSize()
                    .padding(.vertical, CodeBlockView.bodyPadding)
                    .padding(.horizontal, Tokens.Space.sp12)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if cut {
                CardDivider()
                HStack {
                    LowButton(CodeBlockView.showAll(code.lines), variant: .ghost, size: .small) {
                        cell.expandedCode.insert(code.block)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, Tokens.Space.sp4)
                .frame(height: look.scaled(28))
            }
        }
        .lowContextMenu([
            .item(MenuItem(TranscriptA11y.copyCode) { model.copy(code.source) })
        ])
        // A focus stop of the transcript's Up and Down; Mod+C then copies all of it (5.22).
        .focusRing(
            model.focus == TranscriptFocus(row: cell.index, code: code.block),
            corner: Tokens.Radius.md
        )
        .id(TranscriptFocus(row: cell.index, code: code.block))
    }
}
