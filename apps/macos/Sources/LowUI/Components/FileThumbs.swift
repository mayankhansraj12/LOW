import AppKit
import CoreGraphics
import ImageIO
import LowProtocol
import QuickLookThumbnailing
import SwiftUI

/// Thumbnails of attached files (ui-spec 5.26, plan-attachments 7.15): `CGImageSource`
/// thumbnails of at most 512 px, made off the main actor from the host's own JPEG or the
/// file itself, and a PDF's first page from `QLThumbnailGenerator`, which the system runs
/// in its own process. At most `limit` are kept, the least recently used going first; in
/// low-memory mode there are none.
@MainActor public final class FileThumbs {
    public static let shared = FileThumbs()

    /// Thumbnails kept (`[limits] thumb_textures`).
    public nonisolated static let limit = 24
    /// Their long side in pixels (`[limits] thumb_px`).
    public nonisolated static let pixels = 512

    private var kept: [String: CGImage] = [:]
    private var order: [String] = []

    /// How many are kept, for the self-test.
    public var count: Int { kept.count }

    /// A thumbnail already made.
    public func cached(_ path: String) -> CGImage? {
        guard let image = kept[path] else { return nil }
        touch(path)
        return image
    }

    /// The thumbnail of the file at `path`: a picture's own, a PDF's first page; `nil` for
    /// anything else or a file that cannot be read.
    public func thumbnail(_ path: String, kind: AttachKind) async -> CGImage? {
        if let image = cached(path) { return image }
        let image: CGImage? =
            switch kind {
            case .image: await Self.picture(path)
            case .pdf:
                path.lowercased().hasSuffix(".jpg")
                    ? await Self.picture(path)
                    : await Self.firstPage(path)
            default: nil
            }
        if let image { keep(image, for: path) }
        return image
    }

    private func keep(_ image: CGImage, for path: String) {
        kept[path] = image
        touch(path)
        while order.count > Self.limit {
            kept[order.removeFirst()] = nil
        }
    }

    private func touch(_ path: String) {
        order.removeAll { $0 == path }
        order.append(path)
    }

    /// A picture's thumbnail, upright, read off the main actor.
    nonisolated static func picture(_ path: String) async -> CGImage? {
        await Task.detached(priority: .utility) {
            let url = URL(fileURLWithPath: path) as CFURL
            guard let source = CGImageSourceCreateWithURL(url, nil) else { return nil }
            let options: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: pixels,
                kCGImageSourceCreateThumbnailWithTransform: true,
            ]
            return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        }.value
    }

    /// A PDF's first page, drawn by the system's thumbnail service.
    nonisolated static func firstPage(_ path: String) async -> CGImage? {
        let request = QLThumbnailGenerator.Request(
            fileAt: URL(fileURLWithPath: path), size: CGSize(width: 128, height: 128), scale: 2,
            representationTypes: .thumbnail)
        let representation = try? await QLThumbnailGenerator.shared.generateBestRepresentation(
            for: request)
        return representation?.cgImage
    }
}

/// A view's thumbnail of a file, loaded when it appears; `nil` until then, and always in
/// low-memory mode.
struct ThumbLoader: ViewModifier {
    let path: String?
    let kind: AttachKind
    let off: Bool
    @Binding var image: CGImage?

    func body(content: Content) -> some View {
        content.task(id: off ? nil : path) {
            guard !off, let path else {
                image = nil
                return
            }
            image = await FileThumbs.shared.thumbnail(path, kind: kind)
        }
    }
}
