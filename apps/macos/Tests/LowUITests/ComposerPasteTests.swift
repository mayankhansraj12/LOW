import AppKit
import Foundation
import Testing

@testable import LowUI

/// What ⌘V does in the composer (plan-attachments 7.6), on a pasteboard of the test's own:
/// never the user's clipboard.
@MainActor
@Suite("Pasting into the composer: images, copied files, text")
struct ComposerPasteTests {
    /// A private pasteboard, released at the end.
    private func board(_ fill: (NSPasteboard) -> Void) -> NSPasteboard {
        let b = NSPasteboard(name: NSPasteboard.Name("low-test-\(UUID().uuidString)"))
        b.clearContents()
        fill(b)
        return b
    }

    /// A 2 × 2 image as TIFF, as a copied screenshot often is.
    private func tiff() -> Data {
        let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 2, pixelsHigh: 2, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
            bytesPerRow: 0, bitsPerPixel: 0)!
        return rep.tiffRepresentation!
    }

    private func png() -> Data {
        NSBitmapImageRep(data: tiff())!.representation(using: .png, properties: [:])!
    }

    @Test("a screenshot, PNG or TIFF and no text, is an image, sent as PNG")
    func images() {
        let p = png()
        let b1 = board { $0.setData(p, forType: .png) }
        defer { b1.releaseGlobally() }
        #expect(ComposerNSTextView.pasteAction(b1) == .image(p))
        let b2 = board { $0.setData(self.tiff(), forType: .tiff) }
        defer { b2.releaseGlobally() }
        guard case .image(let data) = ComposerNSTextView.pasteAction(b2) else {
            Issue.record("a TIFF is an image")
            return
        }
        #expect(data.prefix(8) == Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]))
    }

    @Test("a file copied in the Finder is the file; text with an image is text")
    func filesAndText() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("low-paste-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("shot.png")
        try png().write(to: file)
        let b1 = board {
            $0.writeObjects([file as NSURL])
            $0.setString("shot.png", forType: .string)
        }
        defer { b1.releaseGlobally() }
        guard case .files(let urls) = ComposerNSTextView.pasteAction(b1) else {
            Issue.record("a copied file is the file")
            return
        }
        #expect(urls.map(\.standardizedFileURL.path) == [file.standardizedFileURL.path])
        let b2 = board {
            $0.setData(self.tiff(), forType: .tiff)
            $0.setString("a caption", forType: .string)
        }
        defer { b2.releaseGlobally() }
        #expect(ComposerNSTextView.pasteAction(b2) == .text)
        let b3 = board { _ in }
        defer { b3.releaseGlobally() }
        #expect(ComposerNSTextView.pasteAction(b3) == .nothing)
    }
}
