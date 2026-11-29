import LowModels
import SwiftUI

/// The chart colours of a look (ui-spec 3.3 "Chart colours"): a built-in theme's own five
/// series and `other` (`Tokens.chartThemes`, validated with the dataviz palette check),
/// else the roles a custom theme keeps (`Tokens.chartSeries`, `Tokens.chartOther`). Slot 5
/// is `other`. Marks wear these; text never does.
public struct UsageChartColors: Equatable {
    public var series: [Rgb]
    public var other: Rgb

    /// The built-in theme whose palette this is, if any.
    public static func theme(of palette: Palette) -> String? {
        Palette.builtinNames.first { Palette.builtin[$0] == palette }
    }

    public init(_ palette: Palette) {
        if let name = Self.theme(of: palette), let own = Tokens.chartThemes[name] {
            let series = own.series.compactMap(Rgb.init(hex:))
            if series.count == own.series.count, let other = Rgb(hex: own.other) {
                self.series = series
                self.other = other
                return
            }
        }
        let fallback = palette.base.accent
        series = Tokens.chartSeries.map { palette.color($0) ?? fallback }
        other = palette.color(Tokens.chartOther) ?? palette.borderStrong
    }

    /// The colour of a slot: 0 to 4 the series, 5 (or beyond the list) `other`.
    public func rgb(_ slot: Int) -> Rgb {
        series.indices.contains(slot) ? series[slot] : other
    }

    public func color(_ slot: Int) -> Color { Color(rgb(slot)) }

    /// The text inside a fill of a slot: white or near-black by the fill's luminance, the
    /// same two in every theme.
    public func ink(on slot: Int) -> Color {
        let c = rgb(slot)
        func lin(_ v: UInt8) -> Double {
            let s = Double(v) / 255
            return s <= 0.04045 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4)
        }
        let l = 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
        return l > 0.36 ? Color(Rgb(0x15, 0x15, 0x1f)) : .white
    }
}

/// Lets the bars' entrance through the page's "no implicit animation" rule: only a
/// transaction that carries this runs an animation on the Usage page.
struct UsageGrowKey: TransactionKey {
    static let defaultValue = false
}
