import LowModels
import LowProtocol
import SwiftUI

/// The context popover (5.18), 320 wide: "Context" and the epoch; the meter's bar at full
/// width; the total; the non-zero categories, largest first, each with a bar 4 high in
/// `border_strong` as long as its share of the largest; the facts in `small` `text_muted`;
/// then "Compact…", which asks first (6.1.5), and "Open the Context tab".
struct ContextPopover: View {
    let model: StatusModel
    let close: () -> Void
    @State private var confirming = false
    @Environment(\.look) private var look

    var body: some View {
        if let summary = model.context, let meter = model.meter {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                HStack {
                    Text("Context").lowFont(.uiStrong).foregroundStyle(look.color(.textStrong))
                    Spacer()
                    Text(summary.epoch).lowFont(.small).foregroundStyle(look.color(.textMuted))
                }
                VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                    MeterBar(meter: meter).frame(height: look.fixed.meterBarH)
                    Text(summary.total)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.text))
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(summary.total))
                if !summary.rows.isEmpty {
                    Grid(
                        alignment: .leading, horizontalSpacing: Tokens.Space.sp8,
                        verticalSpacing: Tokens.Space.sp4
                    ) {
                        ForEach(summary.rows) { row in
                            GridRow {
                                Text(row.name).lowFont(.small).foregroundStyle(look.color(.text))
                                Text(StatusFormat.tokens(row.tokens))
                                    .lowFont(.small, tabular: true)
                                    .foregroundStyle(look.color(.text))
                                    .gridColumnAlignment(.trailing)
                                FillLayout(fraction: row.share) {
                                    Color.clear
                                    Capsule().fill(look.color(.borderStrong))
                                }
                                .frame(height: Tokens.Size.fixed.progress)
                                .accessibilityHidden(true)
                            }
                            .accessibilityElement(children: .combine)
                        }
                    }
                }
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    ForEach(summary.facts, id: \.self) { fact in
                        Text(fact).lowFont(.small, tabular: true)
                    }
                }
                .foregroundStyle(look.color(.textMuted))
                if confirming {
                    VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                        Text(summary.compactQuestion)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.text))
                            .fixedSize(horizontal: false, vertical: true)
                        HStack(spacing: Tokens.Space.sp8) {
                            Spacer()
                            LowButton("Cancel", variant: .ghost, size: .small) {
                                confirming = false
                            }
                            LowButton("Compact", variant: .primary, size: .small) {
                                confirming = false
                                close()
                                Task { try? await model.compact() }
                            }
                        }
                    }
                } else {
                    HStack(spacing: Tokens.Space.sp8) {
                        LowButton("Compact…", size: .small) { confirming = true }
                        LowButton("Open the Context tab", variant: .ghost, size: .small) {
                            close()
                            UserDefaults.standard.set(true, forKey: "low.inspector.visible")
                            model.onOpenContext?()
                        }
                    }
                }
            }
        }
    }
}
