import SwiftUI

/// The transcript's column, which the dock (the queued rows, plan strip, composer and
/// status line) shares (4.4, 6.1.4): min(760, width − 48), centred, with 24 of side padding,
/// or 16 when the chat area is narrower than 560. It measures from what it is offered, so
/// no `GeometryReader` is needed.
struct DockColumn: Layout {
    /// The column's width in a chat area of a width.
    static func width(in area: CGFloat) -> CGFloat {
        let pad =
            area < Tokens.Layout.columnPadNarrowBelow
            ? Tokens.Layout.columnPadMin : Tokens.Layout.columnPad
        return max(0, min(Tokens.Layout.column, area - 2 * pad))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let area = proposal.width ?? Tokens.Layout.column + 2 * Tokens.Layout.columnPad
        let size = child.sizeThatFits(
            ProposedViewSize(width: DockColumn.width(in: area), height: proposal.height))
        return CGSize(width: area, height: size.height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        let width = DockColumn.width(in: bounds.width)
        subviews.first?.place(
            at: CGPoint(x: bounds.minX + (bounds.width - width) / 2, y: bounds.minY),
            proposal: ProposedViewSize(width: width, height: bounds.height))
    }
}
