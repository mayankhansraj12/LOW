import Foundation
import LowClient
import LowProtocol

/// What the model was given of a file, for a reference's popover (plan-attachments 7.8):
/// "report.pdf · page 3" and that page's text, or lines 120 to 140.
public struct FilePeek: Hashable, Sendable {
    /// The reference, `#6.f1:p3`.
    public var handle: String
    public var card: FileCard
    /// "report.pdf · page 3".
    public var title: String
    /// "report.pdf, page 3", for assistive technology and the chip's tooltip.
    public var name: String
    /// The text; `nil` while it is asked for.
    public var text: String?
    /// Why it could not be read.
    public var problem: String?
}

/// The words of a sent file that the app says itself.
public enum FileWords {
    /// "Show 3 more files".
    public static func moreFiles(_ n: Int) -> String {
        "Show \(n) more " + (n == 1 ? "file" : "files")
    }

    /// The "+2" tile's name: "Show 2 more images".
    public static func moreImages(_ n: Int) -> String {
        "Show \(n) more " + (n == 1 ? "image" : "images")
    }

    /// A gallery image's value: "2 of 5".
    public static func position(_ i: Int, of n: Int) -> String { "\(i) of \(n)" }

    /// A reference's name: "report.pdf, page 3", "report.pdf, pages 3 to 5", "notes.md,
    /// lines 120 to 140" (`low_view::attach::reference_name`).
    public static func reference(_ name: String, _ h: Handle) -> String {
        if let p = h.pages {
            return p.lowerBound == p.upperBound
                ? "\(name), page \(p.lowerBound)"
                : "\(name), pages \(p.lowerBound) to \(p.upperBound)"
        }
        if let l = h.lines {
            return l.lowerBound == l.upperBound
                ? "\(name), line \(l.lowerBound)"
                : "\(name), lines \(l.lowerBound) to \(l.upperBound)"
        }
        return name
    }

    /// The popover's title: "report.pdf · page 3".
    public static func peekTitle(_ name: String, _ h: Handle) -> String {
        if let p = h.pages {
            return p.lowerBound == p.upperBound
                ? "\(name) · page \(p.lowerBound)"
                : "\(name) · pages \(p.lowerBound)–\(p.upperBound)"
        }
        if let l = h.lines {
            return l.lowerBound == l.upperBound
                ? "\(name) · line \(l.lowerBound)"
                : "\(name) · lines \(l.lowerBound)–\(l.upperBound)"
        }
        return name
    }

    /// "Remove from LOW…"'s question (plan 7.8).
    public static func removeTitle(_ name: String) -> String { "Remove \(name) from LOW?" }
    public static let removeText =
        "LOW deletes its copy. Chats that used it keep their words, and the model is told the "
        + "file is gone. Your own file is not touched."

    /// A queued message's files, after its first line: " · 2 files".
    public static func queued(_ n: Int) -> String {
        n == 0 ? "" : " · \(n) " + (n == 1 ? "file" : "files")
    }

    /// How a message's files are drawn (plan 7.8): images in a gallery unless low-memory
    /// mode or a file is gone, the rest as cards.
    public static func split(_ files: [FileCard], lowMemory: Bool) -> (
        images: [FileCard], cards: [FileCard]
    ) {
        let images = files.filter { $0.kind == .image && $0.state == nil && !lowMemory }
        let shown = Set(images.map(\.handle))
        return (images, files.filter { !shown.contains($0.handle) })
    }
}

// The files a message carried (plan-attachments 7.8, 7.11): previews, references, and the
// card's menu.
extension TranscriptModel {
    /// Low-memory mode: no thumbnails; an image is a card.
    public var lowMemory: Bool { env.info.lowMemory }

    /// Every file the conversation's messages carried, oldest first, with its cell.
    public var conversationFiles: [(card: FileCard, cell: Int)] {
        cells.filter { $0.kind == .user }.flatMap { cell in
            (cell.files ?? []).map { (card: $0, cell: cell.index) }
        }
    }

    /// The card of a file handle (`#6.f1`, with or without a part).
    public func card(_ handle: String) -> FileCard? {
        guard let h = Handle(handle), let n = h.file else { return nil }
        let base = Handle(turn: h.turn, file: n).description
        return conversationFiles.first {
            $0.card.handle == base || $0.card.n == n && Handle($0.card.handle)?.turn == h.turn
        }?.card
    }

    /// Paths for Quick Look of `cards` (`attach.preview`), leaving out files that are gone.
    public func previewItems(_ cards: [FileCard]) async -> [URL] {
        var out: [URL] = []
        for card in cards where card.state == nil {
            if let path = try? await client.previewPath(blob: card.blob, name: card.name) {
                out.append(URL(fileURLWithPath: path))
            }
        }
        return out
    }

    /// A path to a stored file under its own name, for "Save a copy…".
    public func previewPath(_ card: FileCard) async -> URL? {
        guard card.state == nil,
            let path = try? await client.previewPath(blob: card.blob, name: card.name)
        else { return nil }
        return URL(fileURLWithPath: path)
    }

    /// A reference to a file's pages or lines: its popover, with what the model was given.
    public func peek(_ handle: String) {
        guard let h = Handle(handle), let card = card(handle) else {
            request = .reveal(handle: handle)
            return
        }
        filePeek = FilePeek(
            handle: h.description, card: card, title: FileWords.peekTitle(card.name, h),
            name: FileWords.reference(card.name, h))
        Task { [weak self] in
            guard let self else { return }
            do {
                let part = try await client.fileText(
                    blob: card.blob, pages: h.pages, lines: h.lines)
                if filePeek?.handle == h.description { filePeek?.text = part.text }
            } catch {
                if filePeek?.handle == h.description {
                    filePeek?.problem = (error as? RPCError)?.message ?? "\(error)"
                }
            }
        }
    }

    /// The popover closed.
    public func closePeek() { filePeek = nil }

    /// "Attach again": the stored file goes in the tray.
    public func attachAgain(_ card: FileCard) {
        request = .attachAgain(blob: card.blob, name: card.name)
    }

    /// "Copy reference" on a card: its handle.
    public func copyReference(of card: FileCard) { copyReference(card.handle) }

    /// "Quote in reply" on a card: its handle and name as a quote.
    public func quote(_ card: FileCard) {
        request = .quote(text: TranscriptRef.quote(handle: card.handle, line: card.name))
    }

    /// "Remove from LOW…", once the user said so: the host deletes its copy and marks the
    /// card removed in an update.
    public func removeFromLow(_ card: FileCard) async {
        try? await client.removeFile(blob: card.blob)
    }
}
