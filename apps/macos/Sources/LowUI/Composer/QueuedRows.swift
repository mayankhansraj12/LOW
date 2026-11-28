import LowModels
import LowProtocol
import SwiftUI

/// Messages sent during a turn that wait for it to end (5.17), above the plan strip: each a
/// row 28 high with radius `r.md` and a 1 pt dashed `border` outline, the `clock` glyph in
/// `text_muted`, the message's first line, and "Queued" in `small` `text_muted` at the
/// right. Three rows at most, then "2 more queued". When the host sends its queue, each row
/// ends in a button that takes it back (`Op::Unqueue`, ui-spec 11.4, D9).
struct QueuedRows: View {
    let rows: [ComposerQueuedRow]
    /// Takes a row back, by its id; nil while the rows are the composer's own.
    var takeBack: ((Int) -> Void)?
    @Environment(\.look) private var look

    /// The take-back button's name.
    static let takeBackName = A11y.takeBack

    var body: some View {
        let shown = ComposerQueuedRow.shown(rows)
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            ForEach(shown.rows) { row in
                HStack(spacing: Tokens.Space.sp8) {
                    LowGlyph(.clock).foregroundStyle(look.color(.textMuted))
                    Text(row.firstLine)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: Tokens.Space.sp8)
                    Text("Queued").lowFont(.small).foregroundStyle(look.color(.textMuted))
                    if let takeBack {
                        IconButton(.close, name: QueuedRows.takeBackName, size: .small) {
                            takeBack(row.id)
                        }
                    }
                }
                .padding(.leading, 10)
                .padding(.trailing, takeBack == nil ? 10 : Tokens.Space.sp4)
                .frame(height: look.scaled(28))
                .overlay {
                    RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                        .strokeBorder(
                            look.color(.border),
                            style: StrokeStyle(lineWidth: Tokens.Stroke.hairline, dash: [3, 3]))
                }
                .help(row.text)
                .accessibilityElement(children: takeBack == nil ? .ignore : .contain)
                .accessibilityLabel(Text(row.firstLine))
                .accessibilityValue(Text("Queued"))
            }
            if shown.more > 0 {
                Text("\(shown.more) more queued")
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(.horizontal, 10)
            }
        }
    }
}
