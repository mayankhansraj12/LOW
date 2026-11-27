import LowModels
import LowProtocol
import SwiftUI

/// The session switcher (ui-spec 6.6): while Ctrl is held after Ctrl+Tab, a list 420 wide,
/// placed like the palette, of the nine most recently used sessions, each with its status
/// glyph, title and project; the row that releasing Ctrl opens has the `selected` layer.
/// `PaletteOverlay` shows it once Ctrl has been held 150 ms and handles its keys.
public struct SessionSwitcherView: View {
    let model: SwitcherModel
    @Environment(\.look) private var look

    public init(model: SwitcherModel) {
        self.model = model
    }

    /// Role, name and value of a row: its title, the project and the state's word.
    public nonisolated static func descriptor(_ session: PaletteSession, isHighlighted: Bool)
        -> A11yDescriptor
    {
        A11yDescriptor(
            .row, A11y.session(session.title.isEmpty ? "New session" : session.title),
            value: "\(session.projectName), \(StatusKind(session.status).word)",
            state: isHighlighted ? .selected : [])
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(model.rows.enumerated()), id: \.element.id) { index, session in
                row(session, isHighlighted: index == model.index)
            }
        }
        .padding(Tokens.Space.sp4)
        .frame(width: Tokens.Layout.switcherW)
        .floatingSurface(.modal, corner: Tokens.Radius.xl)
        .accessibilityElement(children: .contain)
    }

    private func row(_ session: PaletteSession, isHighlighted: Bool) -> some View {
        HStack(spacing: 10) {
            StatusGlyph(StatusKind(session.status))
            Text(session.title.isEmpty ? "New session" : session.title)
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .layoutPriority(1)
            Spacer(minLength: Tokens.Space.sp8)
            Text(session.projectName)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
        }
        .lineLimit(1)
        .padding(.horizontal, 10)
        .frame(height: look.size.paletteRow)
        .background {
            if isHighlighted {
                let shape = RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                shape.fill(look.layer(.selected))
                if look.palette.highContrast {
                    shape.strokeBorder(look.color(.border), lineWidth: Tokens.Stroke.hairline)
                }
            }
        }
        .accessibility(
            SessionSwitcherView.descriptor(session, isHighlighted: isHighlighted),
            grouping: .combine)
    }
}
