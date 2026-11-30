import LowModels
import SwiftUI

/// The comment field (plan-design-pass 1.8): under the comment's last line, from the code
/// column's left edge to 8 pt from the right. `raised`, radius `r.md`, a 1 pt outline,
/// `accent` while focused; a plain field in `ui`, one to eight lines; below it the place
/// ("Line 83", "Lines 58–61", "Line 62, removed"), "Cancel" and a secondary "Add comment"
/// (⌘↩). Esc keeps the words as a draft (7.1); only "Cancel" drops them.
struct ReviewCommentEditor: View {
    let model: InspectorModel
    let comment: ReviewComment
    @State private var text = ""
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    /// "Line 43", "Lines 40–47", "Line 43, removed".
    static func place(_ c: ReviewComment) -> String {
        let lines =
            (c.end ?? c.line) > c.line
            ? "Lines \(c.line)\u{2013}\(c.end ?? c.line)" : "Line \(c.line)"
        return c.side == .old ? "\(lines), removed" : lines
    }

    private func actions(place: Bool, keycap: Bool) -> some View {
        HStack(spacing: Tokens.Space.sp6) {
            if place {
                Text(ReviewCommentEditor.place(comment))
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .fixedSize()
            }
            Spacer(minLength: 0)
            LowButton("Cancel", variant: .ghost, size: .small) { model.discardComment() }
                .accessibilityLabel(Text(A11y.discardComment))
                .help("Drop these words")
                .fixedSize()
            if keycap { Keycap(.text("\u{2318}\u{21a9}")) }
            LowButton("Add comment", variant: .secondary, size: .small) { model.saveComment() }
                .accessibilityLabel(Text(A11y.saveComment))
                .help("Add comment (\u{2318}\u{21a9})")
                .fixedSize()
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TextField(
                "", text: $text, prompt: Text("Say what to change\u{2026}"), axis: .vertical
            )
            .lineLimit(1...8)
            .textFieldStyle(.plain)
            .lowFont(.ui)
            .foregroundStyle(look.color(.text))
            .tint(look.color(.accent))
            .focused($focused)
            .focusEffectDisabled()
            .padding(.horizontal, Tokens.Space.sp8)
            .padding(.top, Tokens.Space.sp8)
            .padding(.bottom, Tokens.Space.sp4)
            .accessibilityLabel(Text(A11y.comment))
            .onChange(of: text) { _, new in model.setCommentText(new) }
            .onKeyPress(.return, phases: .down) { press in
                guard press.modifiers.contains(.command) else { return .ignored }
                model.saveComment()
                return .handled
            }
            .onExitCommand { model.escapeComment() }
            // Narrow, the keycap and then the place give way to the buttons.
            ViewThatFits(in: .horizontal) {
                actions(place: true, keycap: true)
                actions(place: true, keycap: false)
                actions(place: false, keycap: false)
            }
            .padding(.horizontal, Tokens.Space.sp6)
            .frame(height: look.scaled(28))
            .padding(.bottom, Tokens.Space.sp2)
        }
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .fill(look.color(.raised))
        )
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .strokeBorder(
                    look.color(focused ? .accent : .border), lineWidth: Tokens.Stroke.hairline)
        )
        .padding(.vertical, Tokens.Space.sp4)
        .padding(.trailing, Tokens.Space.sp8)
        .onAppear {
            text = model.composingText
            // After this layout pass: focused while the scroll is still being laid out, the
            // field would scroll it to itself.
            if model.takeComposerFocus() { DispatchQueue.main.async { focused = true } }
        }
        .accessibilityElement(children: .contain)
    }
}

/// A saved comment (1.8): a note, not a card. `note_bg`, radius `r.sm`, a 2 pt `accent`
/// rail at its leading edge, padded 6 × 8, the words in `ui`; a range shows "lines 58–61"
/// above them. Hovered or focused, "Edit comment" and "Delete comment" show at its top
/// right; a click or Enter edits it.
struct ReviewCommentNote: View {
    let model: InspectorModel
    let comment: ReviewComment
    @State private var isHovered = false
    @FocusState private var isFocused: Bool
    @Environment(\.look) private var look

    private func edit() {
        model.beginComment(
            comment.path, line: comment.line, end: comment.end, side: comment.side,
            code: comment.code)
    }

    var body: some View {
        let range = (comment.end ?? comment.line) > comment.line
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            if range {
                Text("lines \(comment.line)\u{2013}\(comment.end ?? comment.line)")
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.textMuted))
            }
            Text(comment.text)
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.trailing, isHovered || isFocused ? look.scaled(52) : 0)
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp8)
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                .fill(look.layer(.noteBg))
        )
        .overlay(alignment: .leading) {
            UnevenRoundedRectangle(
                topLeadingRadius: Tokens.Radius.sm, bottomLeadingRadius: Tokens.Radius.sm,
                style: .continuous
            )
            .fill(look.color(.accent))
            .frame(width: 2)
        }
        .overlay(alignment: .topTrailing) {
            if isHovered || isFocused {
                HStack(spacing: 0) {
                    IconButton(.edit, name: A11y.editComment, size: .small, action: edit)
                    IconButton(.trash, name: A11y.deleteComment, size: .small) {
                        model.dropComment(comment)
                    }
                }
                .padding(Tokens.Space.sp2)
                .transition(.opacity)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: edit)
        .focusable()
        .focused($isFocused)
        .focusEffectDisabled()
        .onKeyPress(.return) {
            edit()
            return .handled
        }
        .onHover { isHovered = $0 }
        .animation(look.animation(.micro), value: isHovered || isFocused)
        .padding(.vertical, Tokens.Space.sp4)
        .padding(.trailing, Tokens.Space.sp8)
        .help("Edit this comment")
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.comment))
        .accessibilityValue(Text(comment.text))
    }
}
