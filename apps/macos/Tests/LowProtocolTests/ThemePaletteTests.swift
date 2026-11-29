import Foundation
import LowProtocol
import Testing

// `Theme.palette` is proposed (docs/bridge-protocol.md, section 16) and not in the fixtures
// yet: a theme with it decodes into `ThemePalette` and encodes back unchanged, and a theme
// without it stays without it.

/// `low-dark` as `themes.get` sends it, with its resolved palette.
private let lowDarkWithPalette = """
    {"name":"low-dark","dark":true,"terminal_default":false,\
    "colors":{"background":"#121218","surface":"#1a1a24","border":"#30303f",\
    "text":"#e4e4ec","text_muted":"#9c9cb0","accent":"#8f9dff","user":"#a9b4ff",\
    "assistant":"#e4e4ec","thinking":"#8d8da1","tool":"#a8a8bc","success":"#7cc39a",\
    "warning":"#d6b06c","error":"#e58f95","selection":"#2a2d4a","code":"#c3c6d8",\
    "diff_add":"#7cc39a","diff_del":"#e58f95","meter_ok":"#8f9dff","meter_warn":"#d6b06c",\
    "meter_crit":"#e58f95"},"palette":{"base":{"background":"#121218","surface":"#1a1a24",\
    "border":"#30303f","text":"#e4e4ec","text_muted":"#9c9cb0","accent":"#8f9dff",\
    "user":"#a9b4ff","assistant":"#e4e4ec","thinking":"#8d8da1","tool":"#a8a8bc",\
    "success":"#7cc39a","warning":"#d6b06c","error":"#e58f95","selection":"#2a2d4a",\
    "code":"#c3c6d8","diff_add":"#7cc39a","diff_del":"#e58f95","meter_ok":"#8f9dff",\
    "meter_warn":"#d6b06c","meter_crit":"#e58f95"},"sidebar":"#0e0e13",\
    "overlay":"#262630","user_bubble":"#2b2c3e","border_subtle":"#21212c",\
    "border_strong":"#6a6a76","text_strong":"#f4f4f7","text_disabled":"#5e5e6c",\
    "accent_hover":"#9fabff","accent_pressed":"#7b87db","on_accent":"#141624",\
    "on_error":"#201415","quiet":"#858596","error_quiet":"#c196a3",\
    "warning_quiet":"#b9a68e","success_quiet":"#8cb0a5","diff_add_quiet":"#8ab1a4",\
    "diff_del_quiet":"#c495a1","primary":"#f4f4f7","on_primary":"#121218",\
    "raised":"#20202a","hover":{"color":"#e4e4ec","alpha":0.06},\
    "pressed":{"color":"#e4e4ec","alpha":0.1},"selected":{"color":"#e4e4ec","alpha":0.09},\
    "accent_soft":{"color":"#8f9dff","alpha":0.16},"success_soft":{"color":"#7cc39a",\
    "alpha":0.16},"warning_soft":{"color":"#d6b06c","alpha":0.1},\
    "error_soft":{"color":"#e58f95","alpha":0.1},"diff_add_bg":{"color":"#7cc39a",\
    "alpha":0.1},"diff_del_bg":{"color":"#e58f95","alpha":0.1},"scrim":{"color":"#000000",\
    "alpha":0.5},"shadow":{"color":"#000000","alpha":0.45},"highlight":{"color":"#ffffff",\
    "alpha":0.05},"glow":{"color":"#8f9dff","alpha":0.24},"high_contrast":false,\
    "dark":true}}
    """

@Suite("Theme.palette, the resolved palette")
struct ThemePaletteTests {
    @Test("a theme with its palette decodes and encodes back unchanged")
    func roundTrip() throws {
        let data = Data(lowDarkWithPalette.utf8)
        let theme = try Wire.decode(Theme.self, from: data)
        let palette = try #require(theme.palette)
        #expect(palette.base == theme.colors)
        #expect(palette.sidebar == "#0e0e13")
        #expect(palette.onAccent == "#141624")
        #expect(palette.quiet == "#858596")
        #expect(palette.accentSoft == ThemeLayer(color: "#8f9dff", alpha: 0.16))
        #expect(palette.glow == ThemeLayer(color: "#8f9dff", alpha: 0.24))
        #expect(palette.shadow.alpha == 0.45)
        #expect(!palette.highContrast && palette.dark)
        let original = try Wire.decode(JSONValue.self, from: data)
        #expect(try JSONValue(encoding: theme) == original)
    }

    @Test("a theme without a palette keeps none, and encodes without the field")
    func absent() throws {
        let theme = Theme.lowDark
        #expect(theme.palette == nil)
        let json = try JSONValue(encoding: theme)
        #expect(json["palette"] == nil)
        #expect(try json.decode(Theme.self) == theme)
    }
}
