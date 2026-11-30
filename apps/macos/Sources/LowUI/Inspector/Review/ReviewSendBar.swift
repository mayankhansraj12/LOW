import LowModels
import SwiftUI

/// The send bar (plan-design-pass 1.8): present only while there is a draft or an open
/// comment field. The panel's one primary button, "Send 2 comments to LOW" (⌘↩ with focus
/// in the panel), and a ghost "2 drafts" whose popover lists them; below 420 during a turn
/// the right side reads "sent when the turn ends". 44 high [38], `surface`, a hairline
/// above.
struct ReviewSendBar: View {
    let model: InspectorModel
    let width: CGFloat
    /// The panel has focus: ⌘↩ sends.
    let panelFocused: Bool
    @State private var draftsShown = false
    @Environment(\.look) private var look

    static let duringTurn = "sent when the turn ends"

    var body: some View {
        let n = model.sendCount
        HStack(spacing: Tokens.Space.sp8) {
            LowButton(ReviewWords.sendLabel(n), variant: .primary, size: .small) {
                Task { await model.sendComments() }
            }
            .disabled(n == 0 || !model.connected)
            .keyboardShortcut(
                panelFocused && model.composing == nil
                    ? KeyboardShortcut(.return, modifiers: .command) : nil
            )
            .accessibilityLabel(Text(A11y.sendComments))
            .help(
                model.connected
                    ? "\(A11y.sendComments) (\u{2318}\u{21a9})" : ReviewWords.disconnected)
            Spacer(minLength: Tokens.Space.sp8)
            if model.busy && width < CGFloat(ReviewMeasure.keepAllFrom) {
                ViewThatFits(in: .horizontal) {
                    Text(ReviewSendBar.duringTurn)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .fixedSize()
                    Color.clear.frame(width: 0, height: 0)
                }
                .help("Sent when the turn ends")
            } else if !model.drafts.isEmpty {
                LowButton(
                    "\(model.drafts.count) \(model.drafts.count == 1 ? "draft" : "drafts")",
                    variant: .ghost, size: .small, icon: .chevronDown
                ) { draftsShown = true }
                .help(model.busy ? "Sent when the turn ends" : "The comments not sent yet")
                .accessibilityLabel(Text(A11y.drafts))
                .lowPopover(isPresented: $draftsShown) {
                    ReviewDraftsList(model: model) { draftsShown = false }
                }
            }
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.size.reviewSend)
        .background(look.color(.surface))
        .overlay(alignment: .top) { CardDivider() }
    }
}

/// The drafts popover (1.8), 320 wide: each draft as `path:line` in `code_small` with its
/// first line; a click goes to it, `trash` drops it; "Discard all…" at the foot.
struct ReviewDraftsList: View {
    let model: InspectorModel
    let close: () -> Void
    @State private var asking = false
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(model.drafts) { draft in
                HStack(alignment: .top, spacing: Tokens.Space.sp6) {
                    Button {
                        model.reveal(draft)
                        close()
                    } label: {
                        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                            Text(draft.place)
                                .lowFont(.codeSmall)
                                .foregroundStyle(look.color(.textMuted))
                                .lineLimit(1)
                                .truncationMode(.head)
                            Text(draft.text.split(separator: "\n").first.map(String.init) ?? "")
                                .lowFont(.ui)
                                .foregroundStyle(look.color(.text))
                                .lineLimit(1)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    IconButton(.trash, name: A11y.deleteComment, size: .small) {
                        model.dropComment(draft)
                    }
                }
                .padding(.vertical, Tokens.Space.sp4)
            }
            CardDivider().padding(.vertical, Tokens.Space.sp4)
            if asking {
                HStack(spacing: Tokens.Space.sp6) {
                    Text("Discard every draft?")
                        .lowFont(.small)
                        .foregroundStyle(look.color(.text))
                    Spacer(minLength: 0)
                    LowButton("Cancel", variant: .ghost, size: .small) { asking = false }
                    LowButton("Discard", variant: .danger, size: .small) {
                        model.dropAllComments()
                        close()
                    }
                }
            } else {
                LowButton("Discard all\u{2026}", variant: .ghost, size: .small) { asking = true }
            }
        }
        .frame(width: 320 - 2 * Tokens.Space.sp12)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.drafts))
    }
}
