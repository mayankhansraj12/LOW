import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

@Suite("The look: palette roles, sizes, type and motion")
struct ComponentsLookTests {
    @Test("the default look is low-dark, comfortable, at 100 %")
    func defaults() {
        let look = Look()
        #expect(look.palette == Palette.builtin["low-dark"])
        #expect(look.density == .comfortable)
        #expect(look.textScale == 1)
        #expect(look.size == Tokens.Size.comfortable)
        #expect(!look.reduceMotion && !look.lowMemory)
    }

    @Test("the size table follows the density, also when it changes")
    func density() {
        var look = Look(density: .compact)
        #expect(look.size == Tokens.Size.compact)
        look.density = .comfortable
        #expect(look.size == Tokens.Size.comfortable)
        for density in Density.allCases {
            #expect(Look(density: density).size == Tokens.Size.set(density))
        }
    }

    @Test("text size scales heights and icons, not paddings, bars or pane widths")
    func textScale() {
        var look = Look()
        look.textScale = 1.5
        #expect(look.size.control == 42)
        #expect(look.size.input == 48)
        #expect(look.size.row == 42)
        #expect(look.size.bodyLine == 33)
        #expect(look.size.cardPad == Tokens.Size.comfortable.cardPad)
        #expect(look.size.blockGap == Tokens.Size.comfortable.blockGap)
        #expect(look.size.composerPad == Tokens.Size.comfortable.composerPad)
        #expect(look.fixed.icon == 24)
        #expect(look.fixed.statusGlyph == 18)
        #expect(look.fixed.chip == 30)
        #expect(look.fixed.progress == Tokens.Size.fixed.progress)
        #expect(look.fixed.meterBarW == Tokens.Size.fixed.meterBarW)
        // Every step gives whole points.
        for step in Tokens.TextScale.steps {
            let size = Look(textScale: step).size
            #expect(size.control == size.control.rounded())
            #expect(size.sessionRow == size.sessionRow.rounded())
        }
    }

    @Test("each built-in theme has a look, and a theme from the host falls back by name")
    func themes() {
        for name in Palette.builtinNames {
            #expect(Look(theme: name)?.palette == Palette.builtin[name])
        }
        #expect(Look(theme: "solarized") == nil)
        let custom = Theme(
            name: "my-theme", dark: false, colors: Theme.lowDark.colors)
        #expect(Palette.fallback(for: custom) == Palette.lowLight)
        var dark = custom
        dark.dark = true
        #expect(Palette.fallback(for: dark) == Palette.lowDark)
        dark.name = "mono"
        #expect(Palette.fallback(for: dark) == Palette.mono)
    }

    @Test("every colour role and layer reads the palette's field of the same name")
    func roles() {
        #expect(ColorRole.allCases.count == 42)
        #expect(LayerRole.allCases.count == 16)
        for name in Palette.builtinNames {
            let palette = Palette.builtin[name]!
            for role in ColorRole.allCases {
                #expect(palette.rgb(role) == palette.color(role.rawValue), "\(name) \(role)")
            }
            for role in LayerRole.allCases {
                #expect(palette.layer(role) == palette.layer(role.rawValue), "\(name) \(role)")
            }
        }
    }

    @Test("colours convert to sRGB with the layer's opacity")
    func colors() throws {
        let rgb = try #require(Rgb(hex: "#5fbfa6"))
        let resolved = Color(rgb).resolve(in: EnvironmentValues())
        #expect(abs(Double(resolved.red) - 0x5f / 255.0) < 0.002)
        #expect(abs(Double(resolved.green) - 0xbf / 255.0) < 0.002)
        #expect(abs(Double(resolved.blue) - 0xa6 / 255.0) < 0.002)
        #expect(resolved.opacity == 1)
        let layer = Color(Palette.lowDark.hover).resolve(in: EnvironmentValues())
        #expect(abs(Double(layer.opacity) - 0.06) < 0.001)
    }

    @Test("the type scale reads the token file and scales with the text")
    func type() {
        let comfortable = Look()
        let compact = Look(density: .compact)
        for role in TypeRole.allCases {
            #expect(role.style == tokenStyle(role.rawValue), "\(role)")
            #expect(comfortable.fontSize(role) == role.style.size)
            #expect(comfortable.lineSpacing(role) >= 0)
        }
        #expect(comfortable.lineHeight(.body) == 22)
        #expect(compact.lineHeight(.body) == 20)
        #expect(comfortable.lineHeight(.bodyStrong) == 22)
        #expect(compact.lineHeight(.ui) == 18)
        #expect(comfortable.lineHeight(.micro) == 14)
        #expect(comfortable.lineHeight(.term) > 0)
        let large = Look(textScale: 1.25)
        #expect(large.fontSize(.ui) == 13 * 1.25)
        #expect(large.lineHeight(.ui) == (18 * 1.25).rounded())
        #expect(Font.Weight(tokenWeight: 400) == .regular)
        #expect(Font.Weight(tokenWeight: 500) == .medium)
        #expect(Font.Weight(tokenWeight: 600) == .semibold)
    }

    private func tokenStyle(_ name: String) -> Tokens.TextStyle {
        let all: [String: Tokens.TextStyle] = [
            "title": Tokens.TypeScale.title, "heading": Tokens.TypeScale.heading,
            "subheading": Tokens.TypeScale.subheading, "body": Tokens.TypeScale.body,
            "body_strong": Tokens.TypeScale.bodyStrong, "ui": Tokens.TypeScale.ui,
            "ui_medium": Tokens.TypeScale.uiMedium, "ui_strong": Tokens.TypeScale.uiStrong,
            "small": Tokens.TypeScale.small, "small_strong": Tokens.TypeScale.smallStrong,
            "micro": Tokens.TypeScale.micro, "code": Tokens.TypeScale.code,
            "code_small": Tokens.TypeScale.codeSmall, "term": Tokens.TypeScale.term,
            "display": Tokens.TypeScale.display, "metric": Tokens.TypeScale.metric,
        ]
        return all[name]!
    }

    @Test("motion stops with reduced motion and in low-memory mode; the spinner steps")
    func motion() {
        let look = Look()
        #expect(look.animation(.base) != nil)
        #expect(look.exitAnimation != nil)
        #expect(Look(reduceMotion: true).animation(.fast) == nil)
        #expect(Look(lowMemory: true).animation(.slow) == nil)
        #expect(Look(lowMemory: true).exitAnimation == nil)
        #expect(MotionSpeed.fast.seconds == 0.14)
        #expect(MotionSpeed.base.seconds == 0.2)
        #expect(MotionSpeed.slow.seconds == 0.32)
        #expect(look.spinnerFps(reading: false) == 8)
        #expect(look.spinnerFps(reading: true) == 4)
        #expect(Look(lowMemory: true).spinnerFps(reading: false) == 4)
        #expect(look.streamFps == 30)
        #expect(Look(lowMemory: true).streamFps == 20)
    }

    @Test("floating surfaces cast no shadow in high contrast and in low-memory mode")
    func shadows() {
        #expect(Look().shadows)
        #expect(Look(palette: .lowLight).shadows)
        #expect(Look(palette: .mono).shadows)
        #expect(!Look(palette: .highContrast).shadows)
        #expect(!Look(lowMemory: true).shadows)
        #expect(Elevation.overlay.shadow == Tokens.Elevation.overlay)
        #expect(Elevation.modal.shadow == Tokens.Elevation.modal)
    }
}
