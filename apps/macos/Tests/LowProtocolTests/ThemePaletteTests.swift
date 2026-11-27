import Foundation
import LowProtocol
import Testing

// `Theme.palette` is proposed (docs/bridge-protocol.md, section 16) and not in the fixtures
// yet: a theme with it decodes into `ThemePalette` and encodes back unchanged, and a theme
// without it stays without it.

/// `low-dark` as `themes.get` sends it, with its resolved palette.
private let lowDarkWithPalette = """
    {"name":"low-dark","dark":true,"terminal_default":false,\
    "colors":{"background":"#15171b","surface":"#1d2026","border":"#30353f","text":"#d8dbe2",\
    "text_muted":"#99a0ac","accent":"#5fbfa6","user":"#8fb8ff","assistant":"#d8dbe2",\
    "thinking":"#8d94a3","tool":"#c9a86a","success":"#6fcf8f","warning":"#e6b450",\
    "error":"#f17d84","selection":"#2b3a4a","code":"#b8c4d6","diff_add":"#6fcf8f",\
    "diff_del":"#f17d84","meter_ok":"#5fbfa6","meter_warn":"#e6b450","meter_crit":"#f17d84"},\
    "palette":{"base":{"background":"#15171b","surface":"#1d2026","border":"#30353f",\
    "text":"#d8dbe2","text_muted":"#99a0ac","accent":"#5fbfa6","user":"#8fb8ff",\
    "assistant":"#d8dbe2","thinking":"#8d94a3","tool":"#c9a86a","success":"#6fcf8f",\
    "warning":"#e6b450","error":"#f17d84","selection":"#2b3a4a","code":"#b8c4d6",\
    "diff_add":"#6fcf8f","diff_del":"#f17d84","meter_ok":"#5fbfa6","meter_warn":"#e6b450",\
    "meter_crit":"#f17d84"},"sidebar":"#101215","overlay":"#282b31","user_bubble":"#2b3240",\
    "border_subtle":"#23262d","border_strong":"#666a73","text_strong":"#eff1f3",\
    "text_disabled":"#5e626b","accent_hover":"#75c8b2","accent_pressed":"#52a48f",\
    "on_accent":"#0d1b17","on_error":"#221212",\
    "hover":{"color":"#d8dbe2","alpha":0.06},"pressed":{"color":"#d8dbe2","alpha":0.1},\
    "selected":{"color":"#d8dbe2","alpha":0.09},"accent_soft":{"color":"#5fbfa6","alpha":0.16},\
    "success_soft":{"color":"#6fcf8f","alpha":0.16},\
    "warning_soft":{"color":"#e6b450","alpha":0.16},\
    "error_soft":{"color":"#f17d84","alpha":0.16},\
    "diff_add_bg":{"color":"#6fcf8f","alpha":0.16},\
    "diff_del_bg":{"color":"#f17d84","alpha":0.16},"scrim":{"color":"#000000","alpha":0.5},\
    "shadow":{"color":"#000000","alpha":0.45},"high_contrast":false,"dark":true}}
    """

@Suite("Theme.palette, the resolved palette")
struct ThemePaletteTests {
    @Test("a theme with its palette decodes and encodes back unchanged")
    func roundTrip() throws {
        let data = Data(lowDarkWithPalette.utf8)
        let theme = try Wire.decode(Theme.self, from: data)
        let palette = try #require(theme.palette)
        #expect(palette.base == theme.colors)
        #expect(palette.sidebar == "#101215")
        #expect(palette.onAccent == "#0d1b17")
        #expect(palette.accentSoft == ThemeLayer(color: "#5fbfa6", alpha: 0.16))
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
