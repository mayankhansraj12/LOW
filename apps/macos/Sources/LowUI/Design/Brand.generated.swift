// swift-format-ignore-file
//
// Generated from docs/design/brand/mark.toml by
//     cargo run -p low-view --example design_tokens -- brand
// Do not edit by hand. A Rust test fails when this file differs from the generator.

import SwiftUI

/// LOW's mark and wordmark (ui-spec 3.9), in the mark's unit: 1 is the mark's width and y
/// grows down. `BrandMark` and `BrandWordmark` draw them; fill both with `Brand.fill`.
public enum Brand {
    /// The brand's ink.
    public static let ink = Rgb(0x15, 0x15, 0x1f)
    /// The mark's height over its width.
    public static let aspect: CGFloat = 0.4475
    /// The upper bar, a full pill.
    public static let upper = CGRect(x: 0.0106, y: 0.0, width: 0.6266, height: 0.1874)
    public static let upperRadius: CGFloat = 0.0937
    /// The lower bar.
    public static let lower = CGRect(x: 0.0, y: 0.2276, width: 1.0, height: 0.2199)
    public static let lowerRadius: CGFloat = 0.1049
    /// The light: the hole through the lower bar.
    public static let hole = CGPoint(x: 0.876, y: 0.336)
    public static let holeRadius: CGFloat = 0.0579
    /// The wordmark's box, in the mark's unit and origin.
    public static let wordmarkBox = CGRect(x: 1.1588, y: -0.0896, width: 1.3487, height: 0.5599)
    /// The wordmark's baseline.
    public static let baseline: CGFloat = 0.4531
    /// The l: a rectangle.
    public static let wordmarkL = CGRect(x: 1.1588, y: -0.0896, width: 0.1239, height: 0.5427)
    public static let wordmarkOOuter = CGRect(x: 1.3227, y: 0.0239, width: 0.4812, height: 0.4464)
    public static let wordmarkOInner = CGRect(x: 1.4559, y: 0.1375, width: 0.2108, height: 0.2222)
    /// The w: one polygon.
    public static let wordmarkW: [CGPoint] = [
        CGPoint(x: 1.8191, y: 0.0348), CGPoint(x: 1.9346, y: 0.0348),
        CGPoint(x: 2.0045, y: 0.2828), CGPoint(x: 2.0956, y: 0.0348),
        CGPoint(x: 2.2081, y: 0.0348), CGPoint(x: 2.2871, y: 0.2828),
        CGPoint(x: 2.3677, y: 0.0348), CGPoint(x: 2.5075, y: 0.0348),
        CGPoint(x: 2.3631, y: 0.4531), CGPoint(x: 2.2218, y: 0.4531),
        CGPoint(x: 2.1458, y: 0.222), CGPoint(x: 2.0668, y: 0.4531),
        CGPoint(x: 1.927, y: 0.4531), CGPoint(x: 1.7932, y: 0.0348),
    ]
    /// Even-odd, so the hole and the o's counter are cut out.
    public static let fill = FillStyle(eoFill: true, antialiased: true)
    /// The terminal's dot map, `#` lit: one dot is two columns by one row.
    public static let dots1x: [String] = [
        "..#############............",
        ".###############...........",
        "#################..........",
        ".###############...........",
        "..#############............",
        "...........................",
        "..#######################..",
        ".#########################.",
        "#######################..##",
        "#######################..##",
        ".#########################.",
        "..#######################..",
    ]
    /// The apps' dot map, `#` lit, for the launch animation and the new-session state.
    public static let dots2x: [String] = [
        "...#############################......................",
        "..###############################.....................",
        ".#################################....................",
        ".#################################....................",
        ".#################################....................",
        ".#################################....................",
        ".#################################....................",
        ".#################################....................",
        "..###############################.....................",
        "...#############################......................",
        "......................................................",
        "......................................................",
        "...################################################...",
        "..##################################################..",
        ".####################################################.",
        "#############################################....#####",
        "############################################......####",
        "############################################......####",
        "############################################......####",
        "############################################......####",
        "#############################################....#####",
        ".####################################################.",
        "..##################################################..",
        "...################################################...",
    ]

    /// `unit` in the mark's unit, scaled by `scale` from `origin`.
    static func place(_ unit: CGRect, _ origin: CGPoint, _ scale: CGFloat) -> CGRect {
        CGRect(
            x: origin.x + unit.minX * scale, y: origin.y + unit.minY * scale,
            width: unit.width * scale, height: unit.height * scale)
    }
}

/// The mark, as large as fits the rect it is given, centred. Fill it with `Brand.fill`.
public struct BrandMark: Shape {
    public init() {}

    public func path(in rect: CGRect) -> Path {
        let s = min(rect.width, rect.height / Brand.aspect)
        let origin = CGPoint(x: rect.midX - s / 2, y: rect.midY - s * Brand.aspect / 2)
        var p = Path()
        for (bar, radius) in [(Brand.upper, Brand.upperRadius), (Brand.lower, Brand.lowerRadius)] {
            p.addRoundedRect(
                in: Brand.place(bar, origin, s), cornerSize: CGSize(width: radius * s, height: radius * s))
        }
        let r = Brand.holeRadius
        let hole = CGRect(x: Brand.hole.x - r, y: Brand.hole.y - r, width: 2 * r, height: 2 * r)
        p.addEllipse(in: Brand.place(hole, origin, s))
        return p
    }
}

/// The wordmark "low", as large as fits the rect it is given, centred. Fill it with
/// `Brand.fill`.
public struct BrandWordmark: Shape {
    public init() {}

    public func path(in rect: CGRect) -> Path {
        let box = Brand.wordmarkBox
        let s = min(rect.width / box.width, rect.height / box.height)
        let origin = CGPoint(
            x: rect.midX - s * (box.midX), y: rect.midY - s * (box.midY))
        var p = Path()
        p.addRect(Brand.place(Brand.wordmarkL, origin, s))
        p.addEllipse(in: Brand.place(Brand.wordmarkOOuter, origin, s))
        p.addEllipse(in: Brand.place(Brand.wordmarkOInner, origin, s))
        p.addLines(Brand.wordmarkW.map { CGPoint(x: origin.x + $0.x * s, y: origin.y + $0.y * s) })
        p.closeSubpath()
        return p
    }
}
