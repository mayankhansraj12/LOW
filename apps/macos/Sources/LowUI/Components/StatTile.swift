import SwiftUI

/// A stat tile (ui-spec 5.10): a figure with its label. `stat_tile` (72) high, padding 12,
/// fill `surface`, radius `r.md`, no outline (3.3 rule 7). The label in `small`
/// `text_muted`, the value in `metric`, the note in `small` `text_muted` on exactly two
/// lines, so tiles in a row line up. An unknown value is "—", never 0. As a selector (the
/// Usage page) the chosen tile has a 2 pt `accent` underline, not an outline.
///
///     StatTile("Cost", value: "$4.12", note: ["12 sessions", "3 models"])
public struct StatTile: View {
    let label: String
    let value: String?
    let note: [String]
    let isSelected: Bool
    let action: (() -> Void)?
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - value: the figure as words write it; `nil` when it is not known ("—").
    ///   - note: the two lines under the value; fewer are padded, more are cut to two.
    ///   - action: makes the tile a selector (a button, selected when `isSelected`).
    public init(
        _ label: String, value: String?, note: [String] = [], isSelected: Bool = false,
        action: (() -> Void)? = nil
    ) {
        self.label = label
        self.value = value
        self.note = note
        self.isSelected = isSelected
        self.action = action
    }

    /// What an unknown value shows (`low_view::format::UNKNOWN`).
    public nonisolated static let unknown = "—"

    /// The value as the tile shows it: "—" when unknown or empty.
    public nonisolated static func shownValue(_ value: String?) -> String {
        guard let value, !value.isEmpty else { return unknown }
        return value
    }

    /// The note as exactly two lines.
    public nonisolated static func noteLines(_ note: [String]) -> [String] {
        Array((note + ["", ""]).prefix(2))
    }

    /// The width of the chosen tile's underline.
    public nonisolated static let underline: CGFloat = 2

    /// Role, name and value (8.3): a group named by its label, its value "{value}, {note}";
    /// a selector tile is a button, selected when chosen.
    public nonisolated static func descriptor(
        _ label: String, value: String?, note: [String], isSelector: Bool = false,
        isSelected: Bool = false
    ) -> A11yDescriptor {
        let parts = [shownValue(value)] + noteLines(note).filter { !$0.isEmpty }
        return A11yDescriptor(
            isSelector ? .button : .group, label, value: parts.joined(separator: ", "),
            state: isSelected ? .selected : [])
    }

    public var body: some View {
        if let action {
            Button(action: action) {
                Interactive(isSelected: isSelected) { state in tile(state) }
            }
            .pressReporting()
            .focusEffectDisabled()
            .activatesOnEnter(action)
            .accessibility(
                StatTile.descriptor(
                    label, value: value, note: note, isSelector: true, isSelected: isSelected))
        } else {
            tile(.normal)
                .accessibility(StatTile.descriptor(label, value: value, note: note))
        }
    }

    private func tile(_ state: ControlState) -> some View {
        let lines = StatTile.noteLines(note)
        return VStack(alignment: .leading, spacing: 0) {
            Text(label).lowFont(.small).foregroundStyle(look.color(.textMuted)).lineLimit(1)
            Text(StatTile.shownValue(value))
                .lowFont(.metric)
                .foregroundStyle(look.color(value == nil ? .textMuted : .text))
                .lineLimit(1)
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                // An empty line keeps its height, so tiles in a row line up.
                Text(line.isEmpty ? " " : line)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
            }
        }
        .padding(Tokens.Space.sp12)
        .frame(maxWidth: .infinity, minHeight: look.fixed.statTile, alignment: .topLeading)
        .paint(
            Appearance(
                fill: .surface,
                layers: state.isPressed ? [.pressed] : state.isHovered ? [.hover] : [],
                foreground: .text),
            corner: Tokens.Radius.md
        )
        .overlay(alignment: .bottom) {
            if isSelected {
                Rectangle()
                    .fill(look.color(.accent))
                    .frame(height: StatTile.underline)
                    .padding(.horizontal, Tokens.Radius.md)
                    .accessibilityHidden(true)
            }
        }
        .focusRing(state.isFocused, corner: Tokens.Radius.md)
    }
}
