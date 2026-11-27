import SwiftUI

/// A card (ui-spec 5.13, 5.19): radius `r.md`, fill `surface`, a 1 pt `border_subtle`
/// outline. Settings rows and list rows sit in cards, separated by `CardDivider`s; a padded
/// card has `card_pad` (12 [8]) inside.
public struct Card<Content: View>: View {
    let padded: Bool
    let content: Content
    @Environment(\.look) private var look

    public init(padded: Bool = false, @ViewBuilder content: () -> Content) {
        self.padded = padded
        self.content = content()
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            content
        }
        .padding(padded ? look.size.cardPad : 0)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(look.color(.surface)))
        .clipShape(shape)
        .overlay(shape.strokeBorder(look.color(.borderSubtle), lineWidth: Tokens.Stroke.hairline))
    }
}

/// The 1 pt `border_subtle` line between rows of a card, and between panes.
public struct CardDivider: View {
    @Environment(\.look) private var look

    public init() {}

    public var body: some View {
        Rectangle()
            .fill(look.color(.borderSubtle))
            .frame(height: Tokens.Stroke.hairline)
            .accessibilityHidden(true)
    }
}
