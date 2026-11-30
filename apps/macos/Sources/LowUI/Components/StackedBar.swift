import SwiftUI

/// One part of a stacked bar (5.10).
public struct StackedPart: Hashable, Sendable {
    public var label: String
    public var value: Double
    /// The value as the legend writes it ("12.4K").
    public var shown: String
    /// A live part is drawn in `accent` (3.3 rule 8); the others take the ink ramp in
    /// order.
    public var isLive: Bool

    public init(_ label: String, value: Double, shown: String, isLive: Bool = false) {
        self.label = label
        self.value = value
        self.shown = shown
        self.isLive = isLive
    }
}

/// The forms of a stacked bar (5.10).
public enum StackedBarForm: Hashable, Sendable {
    /// `stacked_bar` (8) high, radius 4, with a legend row per part.
    case full
    /// Inside a table row: 120 wide, `progress` (4) high, no legend.
    case row
}

/// A stacked bar (ui-spec 5.10): one whole split into parts, segments 1 pt apart in the
/// ink ramp (3.3), no segment under 2 pt; a live part may be `accent`. The full form has a
/// legend row each: an 8 x 8 swatch (radius 2), the label in `small` `text_muted`, the
/// value and share at the right, tabular.
public struct StackedBar: View {
    let parts: [StackedPart]
    let total: Double?
    let form: StackedBarForm
    @Environment(\.look) private var look

    /// - Parameter total: the whole the parts are shares of; `nil` is their sum. A total
    ///   over the sum leaves the rest of the track empty.
    public init(_ parts: [StackedPart], total: Double? = nil, form: StackedBarForm = .full) {
        self.parts = parts
        self.total = total
        self.form = form
    }

    /// The width of the row form.
    public nonisolated static let rowWidth: CGFloat = 120
    /// The gap between segments.
    public nonisolated static let gap: CGFloat = 1
    /// No drawn segment is narrower.
    public nonisolated static let minSegment: CGFloat = 2
    /// The legend's swatch side.
    public nonisolated static let swatch: CGFloat = 8

    /// The width of each part in a bar of `width`, in whole points: shares of the total,
    /// a part above zero at least 2, the gaps taken from the parts, zero parts dropped to 0.
    public nonisolated static func segmentWidths(
        _ parts: [StackedPart], total: Double? = nil, width: CGFloat
    ) -> [CGFloat] {
        let sum = parts.reduce(0) { $0 + max(0, $1.value) }
        let whole = max(total ?? sum, sum)
        guard whole > 0, width > 0 else { return parts.map { _ in 0 } }
        let shown = parts.filter { $0.value > 0 }.count
        let room = max(0, width - gap * CGFloat(max(0, shown - 1)))
        return parts.map { part in
            guard part.value > 0 else { return 0 }
            return max(minSegment, (CGFloat(part.value / whole) * room).rounded())
        }
    }

    /// A part's share of the whole, in whole percent ("38 %").
    public nonisolated static func share(
        _ part: StackedPart, of parts: [StackedPart], total: Double?
    )
        -> String
    {
        let sum = parts.reduce(0) { $0 + max(0, $1.value) }
        let whole = max(total ?? sum, sum)
        guard whole > 0 else { return "0 %" }
        return "\(Int((max(0, part.value) / whole * 100).rounded())) %"
    }

    /// The colour of the part at `index`: `accent` when live, else the ink ramp in order.
    func color(_ index: Int) -> Color {
        if parts[index].isLive { return look.color(.accent) }
        let ramp = Tokens.inkRamp
        let inked = parts[..<index].filter { !$0.isLive }.count
        return look.color(.text).opacity(ramp[min(inked, ramp.count - 1)])
    }

    /// Role, name and value (8.3): an image whose value lists the parts.
    public nonisolated static func descriptor(_ parts: [StackedPart], total: Double? = nil)
        -> A11yDescriptor
    {
        let value = parts.map { "\($0.label) \($0.shown)" }.joined(separator: ", ")
        return A11yDescriptor(.image, "", value: value)
    }

    public var body: some View {
        let height = form == .full ? look.fixed.stackedBar : look.fixed.progress
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            GeometryReader { geo in
                let widths = StackedBar.segmentWidths(parts, total: total, width: geo.size.width)
                HStack(spacing: StackedBar.gap) {
                    ForEach(Array(parts.enumerated()), id: \.offset) { i, _ in
                        if widths[i] > 0 {
                            Rectangle().fill(color(i)).frame(width: widths[i])
                        }
                    }
                    Spacer(minLength: 0)
                }
                .frame(height: height)
                .background(look.color(.border))
                .clipShape(RoundedRectangle(cornerRadius: height / 2, style: .continuous))
            }
            .frame(height: height)
            .frame(width: form == .row ? StackedBar.rowWidth : nil)
            if form == .full {
                ForEach(Array(parts.enumerated()), id: \.offset) { i, part in
                    HStack(spacing: Tokens.Space.sp8) {
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(color(i))
                            .frame(width: StackedBar.swatch, height: StackedBar.swatch)
                        Text(part.label)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                            .lineLimit(1)
                        Spacer(minLength: Tokens.Space.sp8)
                        Text(part.shown).lowFont(.small, tabular: true)
                        Text(StackedBar.share(part, of: parts, total: total))
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                    }
                }
            }
        }
        .accessibility(StackedBar.descriptor(parts, total: total))
    }
}
