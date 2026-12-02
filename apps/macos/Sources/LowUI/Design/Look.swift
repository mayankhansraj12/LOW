import LowProtocol
import SwiftUI

/// Everything a component needs to draw (ui-spec 12.3): the palette in effect, the size
/// table of the density scaled by the text size, and the switches that change motion and
/// elevation. Components read it from the environment (`@Environment(\.look)`) and never
/// take a colour or a size as a parameter.
public struct Look: Hashable, Sendable {
    /// The colours of the theme in effect.
    public var palette: Palette
    /// The size table of `density` with its heights multiplied by `textScale` (3.5, 3.6).
    /// Paddings and gaps (`blockGap`, `turnGap`, `composerPad`, `cardPad`) are not scaled.
    public var size: SizeSet
    /// Comfortable or compact. Setting it replaces `size`.
    public var density: Density {
        didSet { size = Look.sizes(density, textScale: textScale) }
    }
    /// The step of the "Text size" setting, one of `Tokens.TextScale.steps`. Setting it
    /// rescales `size`.
    public var textScale: Double {
        didSet { size = Look.sizes(density, textScale: textScale) }
    }
    /// The system's "Reduce motion" setting, or the user's (3.8).
    public var reduceMotion: Bool
    /// Low-memory mode (10.3): no shadows, no transitions, a slower spinner.
    public var lowMemory: Bool
    /// `[app] motion`: what the user chose; `auto` until the setting exists (S2).
    public var motionSetting: MotionSetting = .auto
    /// This host has a local model loaded: the `auto` tier is balanced.
    public var localModelLoaded = false

    /// How much moves (3.8): reduced with reduced motion or in low-memory mode, else as
    /// `motionSetting` says (`low_view::motion::Tier::choose`).
    public var motion: MotionTier {
        MotionTier.choose(
            motionSetting, reduceMotion: reduceMotion, lowMemory: lowMemory,
            localModelLoaded: localModelLoaded)
    }

    public init(
        palette: Palette = .lowDark, density: Density = .comfortable, textScale: Double = 1,
        reduceMotion: Bool = false, lowMemory: Bool = false
    ) {
        self.palette = palette
        self.density = density
        self.textScale = textScale
        self.reduceMotion = reduceMotion
        self.lowMemory = lowMemory
        size = Look.sizes(density, textScale: textScale)
    }

    /// The look of a built-in theme, by its name in `Palette.builtinNames`.
    public init?(
        theme name: String, density: Density = .comfortable, textScale: Double = 1,
        reduceMotion: Bool = false, lowMemory: Bool = false
    ) {
        guard let palette = Palette.builtin[name] else { return nil }
        self.init(
            palette: palette, density: density, textScale: textScale,
            reduceMotion: reduceMotion, lowMemory: lowMemory)
    }

    /// The size table of a density at a text scale: heights of controls and rows and the
    /// body line height grow with the text, rounded to whole points; paddings stay.
    public static func sizes(_ density: Density, textScale: Double) -> SizeSet {
        let s = Tokens.Size.set(density)
        func h(_ v: CGFloat) -> CGFloat { scale(v, by: textScale) }
        return SizeSet(
            control: h(s.control), controlLg: h(s.controlLg), input: h(s.input), row: h(s.row),
            sessionRow: h(s.sessionRow), projectRow: h(s.projectRow), header: h(s.header),
            tabBar: h(s.tabBar), statusLine: h(s.statusLine), toolRow: h(s.toolRow),
            paletteRow: h(s.paletteRow), bodyLine: h(s.bodyLine), blockGap: s.blockGap,
            turnGap: s.turnGap, stepGap: s.stepGap, composerPad: s.composerPad, cardPad: s.cardPad,
            reviewSummary: h(s.reviewSummary), reviewIndexRow: h(s.reviewIndexRow),
            reviewFile: h(s.reviewFile), reviewHunk: h(s.reviewHunk), reviewSend: h(s.reviewSend),
            settingsRow: h(s.settingsRow), fileTile: h(s.fileTile), fileWell: h(s.fileWell),
            fileCard: h(s.fileCard), agentRow: h(s.agentRow))
    }

    /// A length that grows with the text (a control's height, an icon), at a text scale.
    public static func scale(_ value: CGFloat, by textScale: Double) -> CGFloat {
        textScale == 1 ? value : (value * CGFloat(textScale)).rounded()
    }

    /// A length that grows with the text, at this look's text scale: the heights and icon
    /// sizes that section 5 states for one component (a toggle's 18, a chip's 20).
    public func scaled(_ value: CGFloat) -> CGFloat {
        Look.scale(value, by: textScale)
    }

    /// `[size.fixed]` at this look's text scale: icons, glyphs, chips, badges and the
    /// smallest target grow with the text; bars, grips and scrollbars do not.
    public var fixed: Tokens.FixedSizes {
        let f = Tokens.Size.fixed
        return Tokens.FixedSizes(
            icon: scaled(f.icon), iconSm: scaled(f.iconSm), iconLg: scaled(f.iconLg),
            hitMin: scaled(f.hitMin), chip: scaled(f.chip), badge: scaled(f.badge),
            statusGlyph: scaled(f.statusGlyph), scrollbar: f.scrollbar,
            resizeGrip: f.resizeGrip, progress: f.progress, meterBarW: f.meterBarW,
            meterBarH: f.meterBarH, fitBar: f.fitBar, loadStage: f.loadStage,
            loadStageGap: f.loadStageGap, loadLabelGap: f.loadLabelGap,
            statTile: scaled(f.statTile), stackedBar: f.stackedBar,
            fileTileMin: f.fileTileMin, fileTileMax: f.fileTileMax, fileCardW: f.fileCardW,
            galleryTile: f.galleryTile, galleryOneW: f.galleryOneW, galleryOneH: f.galleryOneH,
            galleryMin: f.galleryMin)
    }

    /// Floating surfaces cast their shadow (3.7): not in the high-contrast profile and not
    /// in low-memory mode, where the outline becomes `border_strong` instead.
    public var shadows: Bool { !lowMemory && !palette.highContrast }
}

extension Palette {
    /// The built-in `low-dark` palette.
    public static let lowDark = builtin["low-dark"]!
    /// The built-in `low-light` palette.
    public static let lowLight = builtin["low-light"]!
    /// The built-in `high-contrast` palette.
    public static let highContrast = builtin["high-contrast"]!
    /// The built-in `mono` palette, for `NO_COLOR`.
    public static let mono = builtin["mono"]!

    /// The palette for a theme the host names. Until the host sends the resolved palette
    /// (ui-spec 11.4, D3), a built-in theme is looked up by name and any other theme falls
    /// back to `low-dark` or `low-light` by its `dark` flag.
    public static func fallback(for theme: Theme) -> Palette {
        builtin[theme.name] ?? (theme.dark ? lowDark : lowLight)
    }
}

private struct LookKey: EnvironmentKey {
    static let defaultValue = Look()
}

extension EnvironmentValues {
    /// The look every LOW component draws with.
    public var look: Look {
        get { self[LookKey.self] }
        set { self[LookKey.self] = newValue }
    }
}

extension View {
    /// Draws this view and everything in it with `look`.
    public func look(_ look: Look) -> some View {
        environment(\.look, look)
    }

    /// Sets `look` at the root of a window, with the system's "Reduce motion" setting
    /// folded in (9.2).
    public func lowRoot(_ look: Look) -> some View {
        modifier(LookRoot(look: look))
    }
}

private struct LookRoot: ViewModifier {
    let look: Look
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    func body(content: Content) -> some View {
        var look = look
        look.reduceMotion = look.reduceMotion || systemReduceMotion
        return content.environment(\.look, look)
    }
}

/// Pointer and focus states a preview forces, so the gallery can show every state: a
/// component draws them as if the pointer were over it, held down on it, or as if focus had
/// arrived by keyboard.
public struct Interaction: OptionSet, Hashable, Sendable {
    public let rawValue: Int

    public init(rawValue: Int) {
        self.rawValue = rawValue
    }

    /// The pointer is over it.
    public static let hover = Interaction(rawValue: 1)
    /// The pointer is down on it, or Space is held.
    public static let pressed = Interaction(rawValue: 2)
    /// It has keyboard focus.
    public static let focused = Interaction(rawValue: 4)
}

private struct InteractionKey: EnvironmentKey {
    static let defaultValue: Interaction = []
}

extension EnvironmentValues {
    /// States forced by a preview; empty in the app.
    public var previewInteraction: Interaction {
        get { self[InteractionKey.self] }
        set { self[InteractionKey.self] = newValue }
    }
}

extension View {
    /// Draws the components inside as if they were hovered, pressed or focused, for
    /// previews and the gallery. Never used in the app.
    public func previewInteraction(_ interaction: Interaction) -> some View {
        environment(\.previewInteraction, interaction)
    }
}
