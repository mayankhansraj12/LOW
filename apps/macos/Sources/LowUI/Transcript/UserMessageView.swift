import LowModels
import LowProtocol
import SwiftUI

/// A user message (ui-spec 5.19): a bubble at the right edge of the column, at most 85 %
/// of its width; padding 9 x 14, radius `r.xl`, fill `user_bubble`, the text in `body` and
/// `text` as typed, `code` between backticks in the mono font, mentions in it in the mono
/// font and the files they attached as chips under it. More than 12 lines: the first 10,
/// then "Show all 48 lines". On hover or keyboard focus, `copy` and `undo` buttons appear
/// to its left, level with its first line. A message sent with "Send now" says "Steered"
/// above the bubble, in `micro` `text_muted`, 2 above it (F5-05). The files it carried are
/// a group above the bubble, 6 above it (plan-attachments 7.8); with no text there is no
/// bubble.
struct UserMessageView: View {
    let model: TranscriptModel
    let cell: CellModel
    @State private var hovering = false
    @FocusState private var focus: Part?
    @Environment(\.look) private var look

    enum Part: Hashable {
        case copy
        case rewind
    }

    /// The word above a steered message's bubble.
    static let steered = "Steered"

    /// "Show all 48 lines".
    static func showAll(_ lines: Int) -> String {
        "Show all \(TranscriptFormat.count(lines)) lines"
    }

    /// The typed text as the bubble draws it.
    static func text(_ runs: [UserText.Run], look: Look) -> AttributedString {
        var out = AttributedString()
        for run in runs {
            switch run {
            case .plain(let text):
                var part = AttributedString(text)
                part.font = look.font(.body)
                out += part
            case .code(let text):
                var part = AttributedString(text)
                part.font = look.font(.code)
                part.backgroundColor = look.layer(.hover)
                out += part
            case .mention(let text, _):
                var part = AttributedString("@" + text)
                part.font = look.font(.code)
                out += part
            }
        }
        return out
    }

    var body: some View {
        let user = cell.userText
        let long = user.lines.count > Tokens.Limits.userMessageLines && !cell.showsAllLines
        let typed = long ? user.head(Tokens.Limits.userMessageHead) : user.typed
        let showButtons = hovering || focus != nil
        let files = cell.files ?? []
        VStack(alignment: .trailing, spacing: Tokens.Space.sp2) {
            if cell.steered {
                Text(UserMessageView.steered)
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.textMuted))
            }
            if !files.isEmpty {
                MessageFiles(model: model, files: files)
                    .padding(.bottom, Tokens.Space.sp6 - Tokens.Space.sp2)
            }
            if !user.typed.isEmpty || files.isEmpty || (cell.images ?? 0) > 0 {
                bubbleRow(user, typed: typed, long: long, showButtons: showButtons)
            }
        }
        .onHover { hovering = $0 }
        // Just sent: it rises from the composer (1.7 #5).
        .modifier(
            RiseIn(fresh: model.isFresh(cell.index)) { [model, index = cell.index] in
                model.takeFresh(index)
            }
        )
        .lowContextMenu(menu(user))
        .accessibilityElement(children: .contain)
        .accessibility(TranscriptA11y.user(user.typed))
    }

    /// The bubble, with its buttons to its left.
    private func bubbleRow(_ user: UserText, typed: String, long: Bool, showButtons: Bool)
        -> some View
    {
        BubbleRowLayout(
            maxFraction: Tokens.Layout.bubbleMaxFrac, gap: Tokens.Space.sp4,
            buttonsTop: UserMessageView.bubblePadding.top + look.size.bodyLine / 2
                - IconButton.side(.small, look: look) / 2
        ) {
            HStack(spacing: Tokens.Space.sp2) {
                IconButton(.copy, name: TranscriptA11y.copyMessage, size: .small) {
                    model.copy(user.typed)
                }
                .focused($focus, equals: .copy)
                if cell.item != nil && !model.isGuest {
                    IconButton(.undo, name: TranscriptA11y.rewindToHere, size: .small) {
                        model.rewind(to: cell)
                    }
                    .focused($focus, equals: .rewind)
                }
            }
            .opacity(showButtons ? 1 : 0)
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                // The images it carried, before its text (5.17, as the egui bubble).
                if let images = cell.images, images > 0 {
                    SentImages(count: images)
                }
                Text(UserMessageView.text(UserText.runs(typed, attached: user.paths), look: look))
                    .lowFont(.body)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.vertical, MarkdownRenderer.halfLeading(look))
                    .textSelection(.enabled)
                    .accessibilityHidden(true)
                if long {
                    LowButton(
                        UserMessageView.showAll(user.lines.count), variant: .ghost, size: .small
                    ) {
                        cell.showsAllLines = true
                    }
                }
                if !user.attachments.isEmpty {
                    FlowLayout(spacing: Tokens.Space.sp4, lineSpacing: Tokens.Space.sp4) {
                        ForEach(user.attachments, id: \.self) { path in
                            FileChip(model: model, path: path)
                        }
                    }
                }
            }
            .padding(.vertical, UserMessageView.bubblePadding.top)
            .padding(.horizontal, UserMessageView.bubblePadding.side)
            .background(
                RoundedRectangle(cornerRadius: Tokens.Radius.xl, style: .continuous)
                    .fill(look.color(.userBubble)))
        }
    }

    /// The bubble's padding, 9 x 14 (5.19).
    static let bubblePadding = (top: CGFloat(9), side: CGFloat(14))

    /// Its context menu (7.5): Copy, the block's reference items (Copy reference, Copy
    /// link, Quote in reply, Fork from here), and Rewind to here when it has a checkpoint.
    private func menu(_ user: UserText) -> [MenuEntry] {
        var entries = BlockMenu.after(
            [.item(MenuItem("Copy") { model.copy(user.typed) })], model, cell)
        if cell.item != nil && !model.isGuest {
            entries += [.separator, .item(MenuItem("Rewind to here…") { model.rewind(to: cell) })]
        }
        return entries
    }
}

/// The bubble at the trailing edge, at most `maxFraction` of the width, and the buttons to
/// its left, `gap` before it and `buttonsTop` down from its top. The row is as wide as
/// it is offered, so the bubble's width never depends on a GeometryReader.
struct BubbleRowLayout: Layout {
    var maxFraction: CGFloat
    var gap: CGFloat
    var buttonsTop: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard subviews.count == 2 else { return .zero }
        let width = proposal.width ?? subviews[1].sizeThatFits(.unspecified).width / maxFraction
        let bubble = subviews[1].sizeThatFits(
            ProposedViewSize(width: width * maxFraction, height: nil))
        let buttons = subviews[0].sizeThatFits(.unspecified)
        return CGSize(width: width, height: max(bubble.height, buttonsTop + buttons.height))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        guard subviews.count == 2 else { return }
        let bubble = subviews[1].sizeThatFits(
            ProposedViewSize(width: bounds.width * maxFraction, height: nil))
        subviews[1].place(
            at: CGPoint(x: bounds.maxX - bubble.width, y: bounds.minY),
            proposal: ProposedViewSize(bubble))
        let buttons = subviews[0].sizeThatFits(.unspecified)
        subviews[0].place(
            at: CGPoint(
                x: bounds.maxX - bubble.width - gap - buttons.width, y: bounds.minY + buttonsTop),
            proposal: ProposedViewSize(buttons))
    }
}

/// A file chip (5.22): the `file` icon and the path in `code_small`. A click opens the
/// file's diff in the inspector when the session changed it, else the file itself. Its
/// context menu: Open, Show in the file manager, Copy path, Mention in the composer.
struct FileChip: View {
    let model: TranscriptModel
    /// The path, with a line range when the mention had one.
    let path: String

    var body: some View {
        let file = UserText.path(of: path)
        Chip.file(path) { model.openFile(file) }
            .lowContextMenu([
                .item(MenuItem("Open") { model.openFile(file) }),
                .item(MenuItem("Show in the file manager") { model.showInFolder(file) }),
                .item(MenuItem(TranscriptA11y.copyPath) { model.copy(file) }),
                .item(MenuItem("Mention in the composer") { model.mention(file) }),
            ])
    }
}

/// A message the user just sent rises `rise` (12) from the composer and fades in over
/// `base_ms` (1.7 #5), once: the first time its row appears. Scrolled back into view later,
/// it is simply there.
struct RiseIn: ViewModifier {
    /// Asks the model whether this is the first time, and takes the answer.
    let take: () -> Bool
    @State private var risen: Bool
    @Environment(\.look) private var look

    init(fresh: Bool, take: @escaping () -> Bool) {
        self.take = take
        _risen = State(initialValue: !fresh)
    }

    func body(content: Content) -> some View {
        content
            .offset(y: risen ? 0 : Tokens.Motion.rise)
            .opacity(risen ? 1 : 0)
            .onAppear {
                guard !risen else { return }
                let animation = take() ? look.animation(.base) : nil
                withAnimation(animation) { risen = true }
            }
    }
}

/// The images a sent message carried (5.17, F5-07): the host keeps only how many, so one
/// chip with the `image` icon says it ("2 images").
struct SentImages: View {
    let count: Int
    @Environment(\.look) private var look

    static func words(_ n: Int) -> String { n == 1 ? "1 image" : "\(n) images" }

    var body: some View {
        HStack(spacing: Tokens.Space.sp4) {
            LowIcon(.image, size: .small).foregroundStyle(look.color(.textMuted))
            Text(SentImages.words(count)).lowFont(.small).foregroundStyle(look.color(.text))
        }
        .padding(.horizontal, Tokens.Space.sp6)
        .frame(height: look.scaled(22))
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                .fill(look.color(.control))
        )
        .accessibilityElement(children: .ignore)
        .accessibility(A11yDescriptor(.image, SentImages.words(count)))
    }
}
