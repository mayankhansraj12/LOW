import LowModels
import LowProtocol
import SwiftUI

/// Settings › Appearance (6.4): the theme cards, following the system's light or dark
/// setting, density, text size, the transcript's width, reasoning and what it shows, tool
/// steps, code wrapping, reduced motion, the app's motion and launch animation, and
/// low-memory mode.
struct AppearancePage: View {
    let model: SettingsModel

    var body: some View {
        ThemeGrid(model: model)
        Card {
            CatalogRow(model, "ui.follow_system")
            if model.bool("ui.follow_system") {
                CardDivider()
                ThemePickerRow(model: model, id: "ui.theme_light")
                CardDivider()
                ThemePickerRow(model: model, id: "ui.theme_dark")
            }
        }
        Card {
            CatalogRow(model, "app.density")
            CardDivider()
            CatalogRow(model, "app.text_scale")
            CardDivider()
            CatalogRow(model, "app.wide_transcript")
            CardDivider()
            CatalogRow(model, "show_thinking")
            CardDivider()
            CatalogRow(model, "ui.reasoning")
            CardDivider()
            CatalogRow(model, "app.tool_steps")
            CardDivider()
            CatalogRow(model, "app.wrap_code")
            CardDivider()
            ReduceMotionRow(model: model)
            CardDivider()
            CatalogRow(model, "app.motion")
            CardDivider()
            CatalogRow(model, "app.intro")
            CardDivider()
            LowMemoryRow(model: model)
        }
    }
}

/// "Theme": a card per theme, the built-in four first, then those of the themes folder, and
/// "Open the themes folder". With `NO_COLOR` set, a neutral banner says the mono theme is
/// used.
struct ThemeGrid: View {
    let model: SettingsModel

    /// The banner's words (6.4).
    static let noColorText = "NO_COLOR is set: the mono theme is used."

    var body: some View {
        let size = Tokens.Layout.themeCard
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            SettingsGroupTitle("Theme")
            if model.noColor {
                Banner(ThemeGrid.noColorText)
            }
            // Lazy: in low-memory mode only the visible rows of previews are drawn (10.3).
            LazyVGrid(
                columns: [
                    GridItem(
                        .adaptive(minimum: size.width, maximum: size.width),
                        spacing: Tokens.Space.sp12, alignment: .topLeading)
                ], alignment: .leading, spacing: Tokens.Space.sp12
            ) {
                ForEach(model.themeNames, id: \.self) { name in
                    ThemeCard(
                        name: name, theme: model.themes[name],
                        isSelected: model.info.theme.name == name,
                        error: model.themeErrors[name]
                    ) {
                        Task { await model.chooseTheme(name) }
                    }
                }
            }
            if let themes = model.files.first(where: { $0.label == "The themes folder" }) {
                LowButton("Open the themes folder", variant: .ghost) { model.open(themes) }
            }
        }
        .settingsHighlight(model.isHighlighted("theme"))
        .id("theme")
    }
}

/// A theme card (6.4): 148 x 92, a still preview drawn in the theme's own colours (a
/// `background` field, a `surface` bar, two lines of `text`, an `accent` dot) and its name
/// below. Selected: a 2 pt `accent` outline. A theme that does not parse is disabled, with
/// the host's reason.
struct ThemeCard: View {
    let name: String
    let theme: Theme?
    let isSelected: Bool
    let error: String?
    let action: () -> Void
    @Environment(\.look) private var look

    /// Role, name and state: a radio named by the theme, checked when it is in effect.
    nonisolated static func descriptor(_ name: String, isSelected: Bool) -> A11yDescriptor {
        A11yDescriptor(.radio, name, state: isSelected ? .checked : [])
    }

    /// The outline: 2 pt `accent` when selected, else 1 pt `border_subtle`, or
    /// `border_strong` under the pointer.
    static func outline(isSelected: Bool, isHovered: Bool) -> (role: ColorRole, width: CGFloat) {
        if isSelected { return (.accent, Tokens.Stroke.focus) }
        return (isHovered ? .borderStrong : .borderSubtle, Tokens.Stroke.hairline)
    }

    var body: some View {
        Button(action: action) {
            Interactive(isSelected: isSelected) { state in content(state) }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .disabled(theme == nil, reason: error)
        .help(error ?? name)
        .accessibility(ThemeCard.descriptor(name, isSelected: isSelected))
    }

    private func content(_ state: ControlState) -> some View {
        let size = Tokens.Layout.themeCard
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        let outline = ThemeCard.outline(isSelected: isSelected, isHovered: state.isHovered)
        return VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            ThemePreview(palette: Palette.resolved(theme, name: name))
                .frame(width: size.width, height: size.height)
                .clipShape(shape)
                .overlay {
                    shape.strokeBorder(look.color(outline.role), lineWidth: outline.width)
                }
                .focusRing(state.isFocused && !isSelected, corner: Tokens.Radius.md)
            Text(name)
                .lowFont(.small)
                .foregroundStyle(
                    look.color(!state.isEnabled ? .textDisabled : isSelected ? .textStrong : .text)
                )
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .frame(width: size.width, alignment: .leading)
    }
}

/// The still preview of a theme card, in the theme's own colours.
struct ThemePreview: View {
    let palette: Palette

    var body: some View {
        let width = Tokens.Layout.themeCard.width
        let colors = palette.base
        ZStack(alignment: .topLeading) {
            Color(colors.background)
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
                    .fill(Color(colors.surface))
                    .frame(height: Tokens.Space.sp16)
                VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                    Capsule().fill(Color(colors.text))
                        .frame(width: (width * 0.6).rounded(), height: Tokens.Space.sp4)
                    Capsule().fill(Color(colors.text))
                        .frame(width: (width * 0.4).rounded(), height: Tokens.Space.sp4)
                }
            }
            .padding(Tokens.Space.sp12)
            Circle()
                .fill(Color(colors.accent))
                .frame(width: Tokens.Space.sp8, height: Tokens.Space.sp8)
                .padding(Tokens.Space.sp12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        }
        .accessibilityHidden(true)
    }
}

/// "Light theme" and "Dark theme": a picker of the themes `themes.list` names.
private struct ThemePickerRow: View {
    let model: SettingsModel
    let id: String

    var body: some View {
        if let row = SettingsCatalog.row(id) {
            let current = model.current(row)?.stringValue ?? ""
            SettingsRow(row.label) {
                LowPicker(
                    current, name: row.label, kind: .outlined,
                    menu: model.themeNames.map { name in
                        .item(
                            MenuItem(name, isCurrent: name == current, id: name) {
                                Task { await model.change(row, to: .string(name)) }
                            })
                    })
            }
            .settingsHighlight(model.isHighlighted(id))
            .id(id)
        }
    }
}

/// "Reduce motion": on macOS the system's setting decides, or `reduce_motion = true` in
/// config.toml's `[app]`; shown as a fact.
private struct ReduceMotionRow: View {
    let model: SettingsModel
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion
    @Environment(\.look) private var look

    var body: some View {
        SettingsRow(
            "Reduce motion",
            detail: "Follows the system's setting, or reduce_motion in config.toml."
        ) {
            Text(systemReduceMotion || model.bool("app.reduce_motion") ? "On" : "Off")
                .lowFont(.ui)
                .foregroundStyle(look.color(.textMuted))
        }
        .settingsHighlight(model.isHighlighted("app.reduce_motion"))
        .id("app.reduce_motion")
    }
}

/// "Low-memory mode": what it turns off, and whether it is on and why.
private struct LowMemoryRow: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        if let row = SettingsCatalog.row("app.low_memory") {
            SettingsDetailRow(row.label) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    Text(SettingsCatalog.lowMemoryEffect)
                    Text(model.lowMemoryState)
                }
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .fixedSize(horizontal: false, vertical: true)
            } control: {
                ChoicePicker(model: model, row: row, choices: row.choices)
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}
