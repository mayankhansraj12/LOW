import LowModels
import LowProtocol
import SwiftUI

// The look Settings sets (ui-spec 12.3): the theme in effect with its resolved palette, the
// density, the text size and low-memory mode. Choosing a theme, a density or a text size
// changes it at once, in the Settings window and in any window that sets its root with
// `lowRoot(settings:)`.

extension Palette {
    /// The palette the host resolved for a theme (`Theme.palette`, protocol section 16);
    /// nil when a colour does not read.
    public init?(wire: ThemePalette) {
        func rgb(_ hex: String) -> Rgb? { Rgb(hex: hex) }
        func layer(_ l: ThemeLayer) -> Layer? {
            Rgb(hex: l.color).map { Layer(color: $0, alpha: l.alpha) }
        }
        let b = wire.base
        guard let background = rgb(b.background), let surface = rgb(b.surface),
            let border = rgb(b.border), let text = rgb(b.text), let textMuted = rgb(b.textMuted),
            let accent = rgb(b.accent), let user = rgb(b.user), let assistant = rgb(b.assistant),
            let thinking = rgb(b.thinking), let tool = rgb(b.tool), let success = rgb(b.success),
            let warning = rgb(b.warning), let error = rgb(b.error),
            let selection = rgb(b.selection), let code = rgb(b.code),
            let diffAdd = rgb(b.diffAdd), let diffDel = rgb(b.diffDel),
            let meterOk = rgb(b.meterOk), let meterWarn = rgb(b.meterWarn),
            let meterCrit = rgb(b.meterCrit)
        else { return nil }
        guard let sidebar = rgb(wire.sidebar), let overlay = rgb(wire.overlay),
            let userBubble = rgb(wire.userBubble), let borderSubtle = rgb(wire.borderSubtle),
            let borderStrong = rgb(wire.borderStrong), let textStrong = rgb(wire.textStrong),
            let textDisabled = rgb(wire.textDisabled), let accentHover = rgb(wire.accentHover),
            let accentPressed = rgb(wire.accentPressed), let onAccent = rgb(wire.onAccent),
            let onError = rgb(wire.onError), let quiet = rgb(wire.quiet),
            let errorQuiet = rgb(wire.errorQuiet), let warningQuiet = rgb(wire.warningQuiet),
            let successQuiet = rgb(wire.successQuiet), let diffAddQuiet = rgb(wire.diffAddQuiet),
            let diffDelQuiet = rgb(wire.diffDelQuiet), let primary = rgb(wire.primary),
            let onPrimary = rgb(wire.onPrimary), let raised = rgb(wire.raised)
        else { return nil }
        guard let hover = layer(wire.hover), let pressed = layer(wire.pressed),
            let selected = layer(wire.selected), let accentSoft = layer(wire.accentSoft),
            let successSoft = layer(wire.successSoft), let warningSoft = layer(wire.warningSoft),
            let errorSoft = layer(wire.errorSoft), let diffAddBg = layer(wire.diffAddBg),
            let diffDelBg = layer(wire.diffDelBg), let scrim = layer(wire.scrim),
            let shadow = layer(wire.shadow), let highlight = layer(wire.highlight),
            let glow = layer(wire.glow)
        else { return nil }
        // A host that predates the word marks and notes: the built-in profile's opacities.
        let named = wire.highContrast ? "high-contrast" : wire.dark ? "low-dark" : "low-light"
        let profile = Palette.builtin[named] ?? .lowDark
        func layer(_ l: ThemeLayer?, _ color: Rgb, _ fallback: Layer) -> Layer {
            l.flatMap(layer) ?? Layer(color: color, alpha: fallback.alpha)
        }
        let diffAddWord = layer(wire.diffAddWord, diffAdd, profile.diffAddWord)
        let diffDelWord = layer(wire.diffDelWord, diffDel, profile.diffDelWord)
        let noteBg = layer(wire.noteBg, accent, profile.noteBg)
        // And the two D1 roles, by the rules of `[derive]` (the same in every profile).
        let control = wire.control.flatMap(rgb) ?? TermPalette.mix(surface, text, 0.07)
        let ink = wire.ink.flatMap(rgb) ?? TermPalette.mix(text, background, 0.45)
        self.init(
            base: Colors(
                background: background, surface: surface, border: border, text: text,
                textMuted: textMuted, accent: accent, user: user, assistant: assistant,
                thinking: thinking, tool: tool, success: success, warning: warning, error: error,
                selection: selection, code: code, diffAdd: diffAdd, diffDel: diffDel,
                meterOk: meterOk, meterWarn: meterWarn, meterCrit: meterCrit),
            sidebar: sidebar, overlay: overlay, userBubble: userBubble,
            borderSubtle: borderSubtle, borderStrong: borderStrong, textStrong: textStrong,
            textDisabled: textDisabled, accentHover: accentHover, accentPressed: accentPressed,
            onAccent: onAccent, onError: onError, quiet: quiet, errorQuiet: errorQuiet,
            warningQuiet: warningQuiet, successQuiet: successQuiet, diffAddQuiet: diffAddQuiet,
            diffDelQuiet: diffDelQuiet, primary: primary, onPrimary: onPrimary, raised: raised,
            control: control, ink: ink, hover: hover, pressed: pressed, selected: selected,
            accentSoft: accentSoft,
            successSoft: successSoft, warningSoft: warningSoft, errorSoft: errorSoft,
            diffAddBg: diffAddBg, diffDelBg: diffDelBg, diffAddWord: diffAddWord,
            diffDelWord: diffDelWord, noteBg: noteBg, scrim: scrim, shadow: shadow,
            highlight: highlight, glow: glow, highContrast: wire.highContrast, dark: wire.dark)
    }

    /// The palette of a theme: the one the host resolved, else the built-in one of that
    /// name, else `low-dark` or `low-light` by the theme's `dark` flag.
    public static func resolved(_ theme: Theme?, name: String) -> Palette {
        if let wire = theme?.palette, let palette = Palette(wire: wire) { return palette }
        if let builtin = Palette.builtin[name] { return builtin }
        if let theme { return Palette.fallback(for: theme) }
        return .lowDark
    }
}

extension Look {
    /// The look of what Settings holds. Reduced motion is the system's on macOS (9.2), which
    /// `lowRoot` folds in.
    public init(_ appearance: SettingsAppearance) {
        self.init(
            palette: Palette.resolved(appearance.theme, name: appearance.themeName),
            density: Density(rawValue: appearance.density) ?? .comfortable,
            textScale: Look.textStep(appearance.textScale), lowMemory: appearance.lowMemory)
    }

    /// The step of `Tokens.TextScale.steps` nearest to a factor.
    public static func textStep(_ factor: Double) -> Double {
        let steps = Tokens.TextScale.steps.map(Double.init)
        return steps.min { abs($0 - factor) < abs($1 - factor) } ?? 1
    }
}

extension View {
    /// Sets the look of a window from Settings: the theme in effect (with "Follow the
    /// system", the light or dark one as the system's appearance is), the density, the text
    /// size, low-memory mode, and the system's "Reduce motion".
    public func lowRoot(settings: SettingsModel) -> some View {
        modifier(SettingsLookRoot(model: settings))
    }
}

private struct SettingsLookRoot: ViewModifier {
    let model: SettingsModel
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content.lowRoot(Look(model.appearance(systemIsDark: scheme == .dark)))
    }
}
