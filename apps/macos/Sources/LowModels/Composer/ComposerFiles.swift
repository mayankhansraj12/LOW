import Foundation

// Images in the composer (ui-spec 5.17, plan-frontier 3.3, F5-07): PNG or JPEG files of at
// most 5 MB, sent as they are. The composer keeps their paths; `session.send` carries the
// paths and the host reads and checks each file again (`low_core::images`).

/// An image that goes with the next message: a chip above the text.
public struct ComposerImage: Hashable, Sendable, Identifiable {
    public var id: Int
    /// The file on this computer; a pasted image's is in `<cache>/paste/`.
    public var path: String
    /// The size of the file in bytes.
    public var bytes: Int

    public init(id: Int, path: String, bytes: Int) {
        self.id = id
        self.path = path
        self.bytes = bytes
    }

    /// The file name, as the chip shows it.
    public var name: String { URL(fileURLWithPath: path).lastPathComponent }
}

/// The rules and words for images.
public enum ComposerImages {
    /// The most one image may be: 5 MiB, `low_types::IMAGE_MAX_BYTES`.
    public static let maxBytes = 5 * 1024 * 1024

    /// A drop or a paste of an image while the model does not read them.
    public static let noVision = "This model does not read images"
    /// A file that is not a PNG or a JPEG.
    public static let notAnImage = "This is not a PNG or JPEG image"
    /// A file that could not be read.
    public static let unreadable = "This image could not be read"

    /// "This image is 6.2 MB; the limit is 5 MB" (5.17), in MiB as the host counts.
    public static func tooBig(_ bytes: Int) -> String {
        let mb = Double(bytes) / (1024 * 1024)
        return "This image is \(String(format: "%.1f", mb)) MB; the limit is 5 MB"
    }

    /// The image type a file's first bytes say: `png` or `jpg`; `nil` for anything else.
    public static func kind(_ head: Data) -> String? {
        let bytes = [UInt8](head.prefix(8))
        if bytes == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] { return "png" }
        if bytes.count >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
            return "jpg"
        }
        return nil
    }

    /// Whether a dropped file is meant as an image, by its name.
    public static func looksLikeImage(_ path: String) -> Bool {
        ["png", "jpg", "jpeg"].contains(URL(fileURLWithPath: path).pathExtension.lowercased())
    }

    /// Check a file: its size and its first bytes. The size, or why it is not taken.
    public static func check(_ url: URL) -> Result<Int, ImageRefusal> {
        guard let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize,
            let handle = try? FileHandle(forReadingFrom: url)
        else { return .failure(ImageRefusal(unreadable)) }
        defer { try? handle.close() }
        if size > maxBytes { return .failure(ImageRefusal(tooBig(size))) }
        let head = (try? handle.read(upToCount: 8)) ?? Data()
        guard kind(head) != nil else { return .failure(ImageRefusal(notAnImage)) }
        return .success(size)
    }

    /// The name of a pasted image: `paste-20261130-101512.png`, then `-2`, `-3` when the
    /// folder already has one from the same second.
    public static func pasteName(_ date: Date, kind: String, taken: (String) -> Bool) -> String {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = TimeZone(identifier: "UTC")
        format.dateFormat = "yyyyMMdd-HHmmss"
        let stem = "paste-" + format.string(from: date)
        var name = "\(stem).\(kind)"
        var n = 2
        while taken(name) {
            name = "\(stem)-\(n).\(kind)"
            n += 1
        }
        return name
    }
}

/// Why an image was not taken, in words for the status line.
public struct ImageRefusal: Error, Hashable, Sendable {
    public var reason: String
    public init(_ reason: String) { self.reason = reason }
}
