import AppKit
import SwiftUI
import Testing

@testable import LowUI

@MainActor
@Suite("The component gallery")
struct ComponentsGalleryTests {
    @Test(
        "ImageRenderer renders the gallery in every palette and density",
        arguments: Palette.builtinNames)
    func renders(theme: String) throws {
        for density in Density.allCases {
            let look = try #require(Look(theme: theme, density: density))
            let renderer = ImageRenderer(content: ComponentGallery().look(look))
            renderer.scale = 1
            let cg = try #require(renderer.cgImage, "\(theme) \(density)")
            #expect(cg.width == Int(ComponentGallery.width))
            #expect(cg.height > 1000)
            // The page is the palette's background, and something is drawn on it.
            let rep = NSBitmapImageRep(cgImage: cg)
            let background = look.palette.base.background
            #expect(pixel(rep, 1, 1) == [background.r, background.g, background.b])
            #expect(distinctColors(rep) > 8, "\(theme) \(density) is nearly blank")
        }
    }

    /// The red, green and blue samples of a pixel, as stored (the renderer draws in sRGB).
    private func pixel(_ rep: NSBitmapImageRep, _ x: Int, _ y: Int) -> [UInt8] {
        var samples = [Int](repeating: 0, count: max(4, rep.samplesPerPixel))
        rep.getPixel(&samples, atX: x, y: y)
        return samples.prefix(3).map { UInt8(clamping: $0) }
    }

    @Test("the gallery lays out in a window at every text size")
    func textSizes() {
        for step in Tokens.TextScale.steps {
            let host = NSHostingView(rootView: ComponentGallery().look(Look(textScale: step)))
            let size = host.fittingSize
            #expect(size.width >= ComponentGallery.width && size.height > 1000, "\(step)")
        }
    }

    /// With `LOW_GALLERY_OUT` set to a folder, writes the gallery of each palette and
    /// density there as PNG, drawn by AppKit so that fields and menus show too.
    @Test("snapshots for review")
    func snapshots() throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_GALLERY_OUT"], !out.isEmpty
        else { return }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for name in Palette.builtinNames {
            for density in Density.allCases {
                let look = try #require(Look(theme: name, density: density))
                let data = try #require(png(ComponentGallery().look(look)))
                try data.write(to: folder.appendingPathComponent("gallery-\(name)-\(density).png"))
            }
        }
    }

    private func png(_ view: some View) -> Data? {
        let host = NSHostingView(rootView: view)
        let window = TestWindow(
            contentRect: NSRect(origin: .zero, size: host.fittingSize), styleMask: [.borderless],
            backing: .buffered, defer: false)
        window.contentView = host
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        host.layoutSubtreeIfNeeded()
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return nil }
        host.cacheDisplay(in: host.bounds, to: rep)
        return rep.representation(using: .png, properties: [:])
    }

    private func distinctColors(_ rep: NSBitmapImageRep) -> Int {
        var seen = Set<[UInt8]>()
        let step = 7
        for x in stride(from: 0, to: rep.pixelsWide, by: step) {
            for y in stride(from: 0, to: rep.pixelsHigh, by: step) {
                seen.insert(pixel(rep, x, y))
                if seen.count > 64 { return seen.count }
            }
        }
        return seen.count
    }
}
