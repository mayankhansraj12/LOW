import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// A block's handle in the gutter (ui-spec 5.19, F5-06): on hover or keyboard focus it shows
/// at the block's left, level with its first line, in `micro` `text_disabled`; a click
/// copies it and it reads "Copied" for `copied_ms`. Its context menu holds the block's
/// reference items. Showing it changes one row's state on entering and leaving: no frame
/// is asked for afterwards. A guest (the sub-agent sheet's transcript, 6.18) has no
/// handles: they name blocks of the session the composer is for.
struct BlockHandle: ViewModifier {
    let model: TranscriptModel
    let row: TranscriptRow
    /// The row has the transcript's focus ring.
    let focused: Bool
    @State private var hovering = false
    @State private var copied = false
    @Environment(\.look) private var look

    /// The gutter's width, left of the block: the handle ends `gap` before the block.
    static let width: CGFloat = 40
    static let gap: CGFloat = Tokens.Space.sp6

    func body(content: Content) -> some View {
        content
            .padding(.leading, BlockHandle.width)
            .overlay(alignment: .topLeading) {
                if !model.isGuest, let handle = model.handle(of: row),
                    hovering || focused || copied
                {
                    label(handle)
                }
            }
            .onHover { inside in
                if hovering != inside { hovering = inside }
            }
            .padding(.leading, -BlockHandle.width)
    }

    /// The first line's height of the row's block, to sit level with it.
    private var lineHeight: CGFloat {
        switch row {
        case .cell(let i) where model.cell(at: i)?.kind == .user:
            UserMessageView.bubblePadding.top * 2 + look.size.bodyLine
        case .cell(let i) where model.cell(at: i)?.kind == .assistant:
            look.size.bodyLine
        default:
            look.size.row
        }
    }

    private func label(_ handle: String) -> some View {
        Button {
            model.copyReference(handle)
            copied = true
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(Tokens.Motion.copiedMs))
                copied = false
            }
        } label: {
            Text(copied ? TranscriptA11y.copied : handle)
                .lowFont(.micro, tabular: true)
                .foregroundStyle(look.color(copied ? .textMuted : .textDisabled))
                .lineLimit(1)
                .fixedSize()
                .frame(
                    width: BlockHandle.width - BlockHandle.gap, height: lineHeight,
                    alignment: .trailing
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .help(TranscriptA11y.copyReference(handle))
        .lowContextMenu(BlockMenu.entries(model, model.cell(of: row), handle: handle))
        .accessibility(A11yDescriptor(.button, TranscriptA11y.copyReference(handle)))
        .transition(.opacity.animation(look.animation(.fast)))
    }
}

/// The reference items of a block's context menu (7.5, F5-06, F5-08, F5-11): Copy
/// reference, Copy link, Quote in reply, Fork from here, each when the block has what it
/// needs. None in a guest, which is read only (6.18).
enum BlockMenu {
    static let copyLink = A11y.copyLink

    @MainActor static func entries(
        _ model: TranscriptModel, _ cell: CellModel?, handle: String? = nil
    ) -> [MenuEntry] {
        guard let cell, !model.isGuest else { return [] }
        var out: [MenuEntry] = []
        if let handle = handle ?? cell.handle {
            out.append(.item(MenuItem(A11y.copyReference) { model.copyReference(handle) }))
            out.append(.item(MenuItem(copyLink) { model.copyLink(handle) }))
        }
        out.append(.item(MenuItem(A11y.quoteInReply) { model.quote(cell) }))
        if cell.item != nil || model.cells.contains(where: { $0.item != nil }) {
            out.append(.item(MenuItem(A11y.forkFromHere) { model.fork(at: cell) }))
        }
        return out
    }

    /// `entries` after the block's own items, under a separator.
    @MainActor static func after(
        _ own: [MenuEntry], _ model: TranscriptModel, _ cell: CellModel
    ) -> [MenuEntry] {
        let more = entries(model, cell)
        guard !more.isEmpty else { return own }
        return own.isEmpty ? more : own + [.separator] + more
    }
}
