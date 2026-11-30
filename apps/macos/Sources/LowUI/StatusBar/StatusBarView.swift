import LowModels
import LowProtocol
import SwiftUI

/// The chat status line (ui-spec 5.18): one line under the composer, `status_line` high, as
/// wide as the column, side padding 6, `small` type, and 8 below it. At the left what the
/// session is doing; at the right its speeds or cost, and the context meter.
public struct StatusBarView: View {
    let model: StatusModel
    @Environment(\.look) private var look

    public init(model: StatusModel) {
        self.model = model
    }

    public var body: some View {
        if model.status != nil {
            DockColumn {
                HStack(spacing: Tokens.Space.sp8) {
                    StatusLineView(model: model)
                        .layoutPriority(1)
                    Spacer(minLength: Tokens.Space.sp8)
                    if let rates = model.rates {
                        // Speeds and cost are the first thing dropped when space is short.
                        Text(rates)
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                            .lineLimit(1)
                            .fixedSize()
                            .layoutPriority(-1)
                    }
                    ContextMeterView(model: model)
                }
                .padding(.horizontal, Tokens.Space.sp6)
                .frame(height: look.size.statusLine)
            }
            .padding(.bottom, Tokens.Space.sp8)
        }
    }
}

/// The left side of the status line. Its time counts from `phase_since` on the
/// environment's clock; a timeline redraws it every second (every minute while it waits
/// for an approval), and exists only while the line shows a time.
struct StatusLineView: View {
    let model: StatusModel
    @Environment(\.look) private var look

    var body: some View {
        if let hint = model.hint {
            Text(hint)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .accessibility(A11yDescriptor(.status, A11y.text(hint)), grouping: .combine)
        } else if model.ticks {
            TimelineView(.periodic(from: model.phaseSince, by: model.tickSeconds)) { _ in
                StatusLineText(line: model.line())
            }
        } else {
            StatusLineText(line: model.line())
        }
    }
}

/// A status line's glyph, text and muted detail, and "Esc stops" while the turn can be
/// stopped.
struct StatusLineText: View {
    let line: ChatStatusLine?
    @Environment(\.look) private var look

    /// Its role, name and value (8.3, 12.5): the phase's words are the name ("Waiting for
    /// your approval"), the clock and speeds the value.
    static func descriptor(_ line: ChatStatusLine) -> A11yDescriptor {
        A11yDescriptor(.status, A11y.text(line.text), value: line.spokenDetail)
    }

    var body: some View {
        if let line {
            HStack(spacing: Tokens.Space.sp6) {
                glyph(line.glyph)
                (Text(line.text).foregroundStyle(look.color(.text))
                    + Text(line.detail).foregroundStyle(look.color(.textMuted)))
                    .lowFont(.small, tabular: true)
                    .lineLimit(1)
                    .truncationMode(.tail)
                if line.stops {
                    HStack(spacing: Tokens.Space.sp4) {
                        Keycap(.stopTurn)
                        Text("stops").lowFont(.small).foregroundStyle(look.color(.textMuted))
                    }
                    .fixedSize()
                }
            }
            .accessibility(
                StatusLineText.descriptor(line), grouping: .combine)
        }
    }

    /// The spinner, 14, in `accent`: 8 steps a second, 4 while a local model reads.
    @ViewBuilder private func glyph(_ glyph: ChatStatusGlyph?) -> some View {
        switch glyph {
        case .spinner?:
            Spinner(.statusLine, isAnimating: true)
        case .spinnerReading?:
            Spinner(.statusLine, isAnimating: true, isReading: true)
        case .approval?:
            LowGlyph(.diamondFilled).foregroundStyle(look.color(.warning))
        case .question?:
            LowGlyph(.diamondDot).foregroundStyle(look.color(.warning))
        case .clock?:
            LowGlyph(.clock).foregroundStyle(look.color(.textMuted))
        case nil:
            EmptyView()
        }
    }
}
