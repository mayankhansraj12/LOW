import LowModels
import LowProtocol
import SwiftUI

/// Messages sent during a turn that wait for it to end (5.17), above the plan strip: each a
/// row 28 high with radius `r.md` and a 1 pt dashed `border` outline, the `clock` glyph in
/// `text_muted`, the message's first line, and "Queued" in `small` `text_muted` at the
/// right. Three rows at most, then "2 more queued". A row cannot be taken back until the
/// protocol has `Op::Unqueue` (ui-spec 11.4, D9).
struct QueuedRows: View {
    let rows: [ComposerQueuedRow]
    @Environment(\.look) private var look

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
                }
                .padding(.horizontal, 10)
                .frame(height: look.scaled(28))
                .overlay {
                    RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                        .strokeBorder(
                            look.color(.border),
                            style: StrokeStyle(lineWidth: Tokens.Stroke.hairline, dash: [3, 3]))
                }
                .help(row.text)
                .accessibilityElement(children: .ignore)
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
