import AppKit
import SwiftUI
import Testing

@testable import LowUI

@MainActor
@Suite("Icons and glyphs")
struct ComponentsIconTests {
    @Test("the enums name exactly the icons and glyphs of the token file")
    func names() {
        #expect(Icon.allCases.map(\.rawValue).sorted() == Tokens.icons.keys.sorted())
        #expect(Glyph.allCases.map(\.rawValue).sorted() == Tokens.glyphs.keys.sorted())
        #expect(Icon.allCases.count == 55)
        #expect(LowIcon(name: "search") != nil)
        #expect(LowIcon(name: "not-an-icon") == nil)
    }

    @Test("LowIcon parses every path, with only M, L, C and Z, inside its grid")
    func parses() {
        func check(_ name: String, _ paths: IconPaths, _ parsed: ParsedPaths, grid: CGFloat) {
            #expect(parsed.isValid, "\(name)")
            #expect(paths.stroke != nil || paths.fill != nil, "\(name) has no path")
            #expect((paths.stroke == nil) == parsed.stroke.isEmpty, "\(name) stroke")
            #expect((paths.fill == nil) == parsed.fill.isEmpty, "\(name) fill")
            for command in parsed.stroke + parsed.fill {
                for p in command.points {
                    #expect((0...grid).contains(p.x) && (0...grid).contains(p.y), "\(name) \(p)")
                }
            }
        }
        for icon in Icon.allCases {
            check(icon.rawValue, icon.paths, icon.shape, grid: 16)
        }
        for glyph in Glyph.allCases {
            check(glyph.rawValue, glyph.paths, glyph.shape, grid: 12)
        }
    }

    @Test("every icon shows an SF Symbol that exists, except the two drawn ones")
    func symbols() {
        let drawn = Icon.allCases.filter { $0.symbol == nil }
        #expect(drawn == [.logo, .thought])
        for icon in Icon.allCases {
            guard let symbol = icon.symbol else { continue }
            #expect(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil) != nil,
                "\(icon): \(symbol)")
        }
        for glyph in Glyph.allCases {
            #expect(glyph.paths.sf == nil)
        }
    }

    @Test("the parser reads SVG's repetition and refuses anything else")
    func parser() {
        #expect(
            PathData.parse("M1 2 L3 4 Z")
                == [.move(CGPoint(x: 1, y: 2)), .line(CGPoint(x: 3, y: 4)), .close])
        // Pairs after a move are lines; numbers after a command repeat it.
        #expect(
            PathData.parse("M0 0 1 1 L2,2 3 3")
                == [
                    .move(.zero), .line(CGPoint(x: 1, y: 1)), .line(CGPoint(x: 2, y: 2)),
                    .line(CGPoint(x: 3, y: 3)),
                ])
        #expect(
            PathData.parse("M0 0 C1 1 2 2 3 3")
                == [
                    .move(.zero),
                    .curve(CGPoint(x: 1, y: 1), CGPoint(x: 2, y: 2), CGPoint(x: 3, y: 3)),
                ])
        #expect(PathData.parse("M-1.5-2 L.5 .5")?.first == .move(CGPoint(x: -1.5, y: -2)))
        for bad in [
            "", "L1 1", "M1", "M1 2 3", "m1 2", "M1 2 H3", "M1 2 V3", "M1 2 Q1 1 2 2",
            "M1 2 C1 2 3 4", "M1 2 Z 3", "M1 2 A1 1 0 0 1 2 2", "M1..2 3", "M1 2 x",
        ] {
            #expect(PathData.parse(bad) == nil, "\(bad)")
        }
    }

    @Test("icons and glyphs draw at their sizes, scaled with the text")
    func render() throws {
        for size in [IconSize.mini, .small, .regular, .large] {
            let image = try #require(rendered(LowIcon(.thought, size: size)))
            #expect(image.size.width == size.points)
        }
        let large = try #require(rendered(LowIcon(.logo).look(Look(textScale: 1.5))))
        #expect(large.size.width == 24)
        for glyph in Glyph.allCases {
            let image = try #require(rendered(LowGlyph(glyph).foregroundStyle(.white)))
            #expect(image.size == CGSize(width: 12, height: 12), "\(glyph)")
            #expect(inked(image), "\(glyph) draws nothing")
        }
        #expect(inked(try #require(rendered(LowIcon(.logo).foregroundStyle(.white)))))
    }

    private func rendered(_ view: some View) -> NSImage? {
        let renderer = ImageRenderer(content: view)
        renderer.scale = 1
        return renderer.nsImage
    }

    /// The image has at least one pixel that is not transparent.
    private func inked(_ image: NSImage) -> Bool {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
            return false
        }
        let rep = NSBitmapImageRep(cgImage: cg)
        for x in 0..<rep.pixelsWide {
            for y in 0..<rep.pixelsHigh where (rep.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0 {
                return true
            }
        }
        return false
    }
}
