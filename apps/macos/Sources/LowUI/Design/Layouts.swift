import SwiftUI

// Layouts the components share. Each measures from what it is offered, so no component
// needs a GeometryReader, which 10.4 keeps out of rows.

/// Sizes its content to the content's own width, but never wider than `max` nor than the
/// width offered: a label in it is cut with an ellipsis instead of overflowing (an inline
/// picker is at most 220 wide, a tooltip 280).
struct CappedWidth: Layout {
    let max: CGFloat

    init(_ max: CGFloat) {
        self.max = max
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let ideal = child.sizeThatFits(ProposedViewSize(width: nil, height: proposal.height))
        let width = Swift.min(ideal.width, max, proposal.width ?? .infinity)
        return child.sizeThatFits(ProposedViewSize(width: width, height: proposal.height))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        subviews.first?.place(
            at: bounds.origin,
            proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
}

/// Lays its children out in lines, left to right, starting a new line when the next one
/// does not fit: each child at its own size, `spacing` apart, lines `lineSpacing` apart (the
/// legend of the memory-fit bar, rows of chips).
struct FlowLayout: Layout {
    var spacing: CGFloat
    var lineSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let lines = arrange(subviews, width: proposal.width ?? .infinity)
        let width = lines.map(\.width).max() ?? 0
        let height =
            lines.map(\.height).reduce(0, +) + lineSpacing * CGFloat(max(0, lines.count - 1))
        return CGSize(width: width, height: height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        var y = bounds.minY
        for line in arrange(subviews, width: bounds.width) {
            var x = bounds.minX
            for (index, size) in zip(line.indices, line.sizes) {
                subviews[index].place(
                    at: CGPoint(x: x, y: y + (line.height - size.height) / 2),
                    proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += line.height + lineSpacing
        }
    }

    private struct Line {
        var indices: [Int] = []
        var sizes: [CGSize] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> [Line] {
        var lines: [Line] = []
        var line = Line()
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            let needed = line.indices.isEmpty ? size.width : line.width + spacing + size.width
            if !line.indices.isEmpty && needed > width {
                lines.append(line)
                line = Line()
            }
            line.width = line.indices.isEmpty ? size.width : line.width + spacing + size.width
            line.indices.append(index)
            line.sizes.append(size)
            line.height = max(line.height, size.height)
        }
        if !line.indices.isEmpty { lines.append(line) }
        return lines
    }
}

/// A bar and its fill: the first child (the track) takes the whole bounds; every other
/// child starts at the left and is `fraction` of the width, in whole points (5.10: "its
/// filled width is rounded to whole points").
struct FillLayout: Layout {
    var fraction: Double

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (index, subview) in subviews.enumerated() {
            let width =
                index == 0 ? bounds.width : ProgressBar.filledWidth(fraction, of: bounds.width)
            subview.place(
                at: bounds.origin, proposal: ProposedViewSize(width: width, height: bounds.height))
        }
    }
}

/// The parts of a memory-fit bar, left to right, `gap` apart, each as wide as
/// `FitBar.segmentWidths` says for the bar's width.
struct FitPartsLayout: Layout {
    var plan: MemoryPlan
    var gap: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        let widths = FitBar.segmentWidths(plan, width: bounds.width)
        var x = bounds.minX
        for (index, subview) in subviews.enumerated() {
            let width = index < widths.count ? widths[index] : 0
            subview.place(
                at: CGPoint(x: x, y: bounds.minY),
                proposal: ProposedViewSize(width: width, height: bounds.height))
            if width > 0 { x += width + gap }
        }
    }
}

/// Lines of a skeleton: one child to a line of `lineHeight`, each `barHeight` high, centred
/// in its line, and as wide as its fraction of the width, the fractions taken in turn.
struct SkeletonLayout: Layout {
    var fractions: [CGFloat]
    var lineHeight: CGFloat
    var barHeight: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        CGSize(
            width: proposal.replacingUnspecifiedDimensions().width,
            height: lineHeight * CGFloat(subviews.count))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        guard !fractions.isEmpty else { return }
        for (index, subview) in subviews.enumerated() {
            let width = (bounds.width * fractions[index % fractions.count]).rounded()
            subview.place(
                at: CGPoint(
                    x: bounds.minX,
                    y: bounds.minY + lineHeight * CGFloat(index) + (lineHeight - barHeight) / 2),
                proposal: ProposedViewSize(width: width, height: barHeight))
        }
    }
}
