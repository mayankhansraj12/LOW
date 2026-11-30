import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// A sent message's files (plan-attachments 7.8): a group above its bubble, at the
/// column's right edge, 6 above it. Images first in a gallery, then the other files as
/// cards stacked `sp6` apart; more than four cards show three and "Show 3 more files". In
/// low-memory mode there are no thumbnails: an image is a card.
struct MessageFiles: View {
    let model: TranscriptModel
    let files: [FileCard]
    @State private var allCards = false

    /// Cards shown before "Show 3 more files" (`[limits] file_cards`).
    static let cards = Tokens.Limits.fileCards

    /// The cards shown: all up to four, else the first three.
    static func shown(_ cards: [FileCard], all: Bool) -> [FileCard] {
        cards.count > MessageFiles.cards && !all
            ? Array(cards.prefix(MessageFiles.cards - 1)) : cards
    }

    var body: some View {
        let split = FileWords.split(files, lowMemory: model.lowMemory)
        let cards = MessageFiles.shown(split.cards, all: allCards)
        VStack(alignment: .trailing, spacing: Tokens.Space.sp6) {
            if !split.images.isEmpty {
                ImageGallery(model: model, images: split.images, files: files)
            }
            ForEach(cards) { card in
                MessageFileCard(model: model, card: card, files: files)
            }
            if cards.count < split.cards.count {
                let more = split.cards.count - cards.count
                LowButton(FileWords.moreFiles(more), variant: .ghost, size: .small) {
                    allCards = true
                }
                .fixedSize()
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .accessibilityElement(children: .contain)
        .accessibility(
            A11yDescriptor(
                .group, A11y.attachments,
                value: ComposerFiles.groupValue(files: files.count, tokens: nil)),
            grouping: .contain)
    }

    /// Quick Look over the message's files, from `card` (plan 7.11).
    @MainActor static func preview(
        _ model: TranscriptModel, _ files: [FileCard], from card: FileCard
    ) {
        let live = files.filter { $0.state == nil }
        let index = live.firstIndex { $0.handle == card.handle } ?? 0
        Task {
            let items = await model.previewItems(live)
            QuickLook.shared.show(items, at: index)
        }
    }
}

/// The images of a message (plan 7.8): one in its own shape, at most 320 x 240 and no side
/// under 96; two to four in a row of 120 x 120 tiles, filled and clipped; five or more as
/// three tiles and a fourth that reads "+2", which opens the preview at the fourth image.
struct ImageGallery: View {
    let model: TranscriptModel
    let images: [FileCard]
    let files: [FileCard]
    @Environment(\.look) private var look

    /// Images shown before the "+2" tile (`[limits] gallery_tiles`).
    static let tiles = Tokens.Limits.galleryTiles

    /// The size of a message's one image: its own shape within `gallery_one_w` x
    /// `gallery_one_h`, no side under `gallery_min`.
    static func size(_ card: FileCard, _ look: Look) -> CGSize {
        let f = look.fixed
        let w = CGFloat(card.width ?? 0)
        let h = CGFloat(card.height ?? 0)
        guard w > 0, h > 0 else { return CGSize(width: f.galleryOneW, height: f.galleryOneH) }
        let scale = min(f.galleryOneW / w, f.galleryOneH / h, 1)
        return CGSize(
            width: max((w * scale).rounded(), f.galleryMin),
            height: max((h * scale).rounded(), f.galleryMin))
    }

    var body: some View {
        let side = look.fixed.galleryTile
        HStack(spacing: Tokens.Space.sp6) {
            if images.count == 1, let one = images.first {
                GalleryImage(
                    model: model, card: one, size: ImageGallery.size(one, look), index: 1,
                    count: 1, files: files)
            } else {
                let many = images.count > ImageGallery.tiles
                let shown = many ? Array(images.prefix(ImageGallery.tiles - 1)) : images
                ForEach(Array(shown.enumerated()), id: \.element.id) { i, card in
                    GalleryImage(
                        model: model, card: card, size: CGSize(width: side, height: side),
                        index: i + 1, count: images.count, files: files)
                }
                if many {
                    MoreImages(count: images.count - shown.count, side: side) {
                        MessageFiles.preview(model, files, from: images[shown.count])
                    }
                }
            }
        }
    }
}

/// One image of a message's gallery: its thumbnail filled and clipped, radius `r.md`, a 1
/// pt `border_subtle`; `border_strong` on hover. A click, Enter or Space previews it.
struct GalleryImage: View {
    let model: TranscriptModel
    let card: FileCard
    let size: CGSize
    let index: Int
    let count: Int
    let files: [FileCard]
    @State private var thumb: CGImage?
    @Environment(\.look) private var look

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        Button {
            MessageFiles.preview(model, files, from: card)
        } label: {
            Interactive { state in
                ZStack {
                    shape.fill(look.color(.surface))
                    if let thumb {
                        Image(decorative: thumb, scale: 1)
                            .resizable()
                            .scaledToFill()
                            .frame(width: size.width, height: size.height)
                    } else {
                        LowIcon(.image).foregroundStyle(look.color(.textMuted))
                    }
                }
                .frame(width: size.width, height: size.height)
                .clipShape(shape)
                .overlay(
                    shape.strokeBorder(
                        look.color(state.isHovered ? .borderStrong : .borderSubtle),
                        lineWidth: Tokens.Stroke.hairline)
                )
                .focusRing(state.isFocused, corner: Tokens.Radius.md)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter { MessageFiles.preview(model, files, from: card) }
        .onKeyPress(.space) {
            MessageFiles.preview(model, files, from: card)
            return .handled
        }
        .help(card.name)
        .modifier(ThumbLoader(path: card.thumb, kind: .image, off: model.lowMemory, image: $thumb))
        .lowContextMenu(MessageFileCard.menu(model, card, files))
        .accessibility(
            A11yDescriptor(
                .button, A11y.fileImage(card.name), value: FileWords.position(index, of: count)))
    }
}

/// The gallery's last tile past four images: "+2" in `ui_strong` on `surface`.
struct MoreImages: View {
    let count: Int
    let side: CGFloat
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        Button(action: action) {
            Interactive { state in
                Text("+\(count)")
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.text))
                    .frame(width: side, height: side)
                    .background(shape.fill(look.color(.surface)))
                    .overlay(
                        shape.strokeBorder(
                            look.color(state.isHovered ? .borderStrong : .borderSubtle),
                            lineWidth: Tokens.Stroke.hairline)
                    )
                    .focusRing(state.isFocused, corner: Tokens.Radius.md)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(A11yDescriptor(.button, FileWords.moreImages(count)))
    }
}

/// A sent file as a card (plan 7.8): the transcript's `FileCardView`, its picture (an
/// image's thumbnail, a PDF's first page from Quick Look), and its menu.
struct MessageFileCard: View {
    let model: TranscriptModel
    let card: FileCard
    let files: [FileCard]
    @State private var thumb: CGImage?
    @State private var path: String?

    var body: some View {
        FileCardView(card, thumb: thumb) { MessageFiles.preview(model, files, from: card) }
            .onKeyPress(.space) {
                MessageFiles.preview(model, files, from: card)
                return .handled
            }
            .task(id: card.handle) {
                // A PDF's picture comes from Quick Look, of the host's copy under its name.
                guard path == nil, card.state == nil, !model.lowMemory else { return }
                if let thumb = card.thumb {
                    path = thumb
                } else if card.kind == .pdf {
                    path = await model.previewPath(card)?.path
                }
            }
            .modifier(
                ThumbLoader(
                    path: path, kind: card.thumb != nil ? .image : card.kind, off: model.lowMemory,
                    image: $thumb)
            )
            .lowContextMenu(MessageFileCard.menu(model, card, files))
    }

    /// The card's menu (plan 7.8): Preview · Copy reference · Quote in reply · Attach again ·
    /// Save a copy… · Remove from LOW…. A file that is gone has only the reference items.
    @MainActor static func menu(_ model: TranscriptModel, _ card: FileCard, _ files: [FileCard])
        -> [MenuEntry]
    {
        let gone = card.state != nil
        var out: [MenuEntry] = []
        if !gone {
            out.append(
                .item(MenuItem("Preview") { MessageFiles.preview(model, files, from: card) }))
        }
        out += [
            .item(MenuItem(A11y.copyReference) { model.copyReference(of: card) }),
            .item(MenuItem(A11y.quoteInReply) { model.quote(card) }),
        ]
        guard !gone else { return out }
        out += [
            .item(MenuItem("Attach again") { model.attachAgain(card) }),
            .item(MenuItem("Save a copy…") { Task { await saveCopy(model, card) } }),
            .separator,
            .item(
                MenuItem("Remove from LOW…", isDestructive: true) {
                    if confirmRemove(card.name) { Task { await model.removeFromLow(card) } }
                }),
        ]
        return out
    }

    /// "Save a copy…": the save panel, then the host's copy written where it says.
    @MainActor static func saveCopy(_ model: TranscriptModel, _ card: FileCard) async {
        guard let from = await model.previewPath(card) else { return }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = card.name
        guard panel.runModal() == .OK, let to = panel.url else { return }
        try? FileManager.default.removeItem(at: to)
        try? FileManager.default.copyItem(at: from, to: to)
    }

    /// "Remove from LOW…" asks first (plan 7.8): Cancel, and a danger Remove.
    @MainActor static func confirmRemove(_ name: String) -> Bool {
        let alert = NSAlert()
        alert.messageText = FileWords.removeTitle(name)
        alert.informativeText = FileWords.removeText
        let remove = alert.addButton(withTitle: "Remove")
        remove.hasDestructiveAction = true
        alert.addButton(withTitle: "Cancel")
        return alert.runModal() == .alertFirstButtonReturn
    }
}

/// A file reference's popover (plan 7.8): titled "report.pdf · page 3", the text the model
/// was given of that page or those lines, and a ghost "Open the file".
struct FilePeekView: View {
    let model: TranscriptModel
    let peek: FilePeek
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            HStack {
                Text(peek.title)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.textStrong))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: Tokens.Space.sp8)
                IconButton(.close, name: A11y.closePreview, size: .small) { model.closePeek() }
            }
            ScrollView(.vertical) {
                Group {
                    if let text = peek.text {
                        Text(text).lowFont(.codeSmall).foregroundStyle(look.color(.text))
                            .textSelection(.enabled)
                    } else if let problem = peek.problem {
                        Text(problem).lowFont(.small).foregroundStyle(look.color(.textMuted))
                    } else {
                        Text("Reading…").lowFont(.small).foregroundStyle(look.color(.textMuted))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 320)
            HStack {
                Spacer()
                LowButton("Open the file", variant: .ghost, size: .small) {
                    MessageFiles.preview(model, [peek.card], from: peek.card)
                }
                .fixedSize()
            }
        }
        .padding(Tokens.Space.sp12)
        .frame(width: 480)
        .background(look.color(.overlay))
        .accessibilityElement(children: .contain)
        .accessibility(A11yDescriptor(.dialog, peek.name), grouping: .contain)
    }
}
