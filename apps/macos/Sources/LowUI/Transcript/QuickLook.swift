import AppKit
import Quartz

/// The preview on the Mac (plan-attachments 7.11): Quick Look, the system's own panel. Its
/// items are the files of one message, or of the tray, as paths the host made under each
/// file's own name (`attach.preview`); the arrow keys move between them, Space and Esc
/// close it. It draws images, PDFs, text and Office files with no code of LOW's, and for a
/// picture it is the lightbox.
@MainActor final class QuickLook: NSObject, QLPreviewPanelDataSource, QLPreviewPanelDelegate {
    static let shared = QuickLook()

    /// What the panel shows, in order. The panel asks on the main thread.
    nonisolated(unsafe) private(set) var items: [URL] = []

    /// Show `urls` from the one at `index`; nothing when there are none.
    func show(_ urls: [URL], at index: Int) {
        guard !urls.isEmpty, let panel = QLPreviewPanel.shared() else { return }
        items = urls
        panel.dataSource = self
        panel.delegate = self
        panel.reloadData()
        panel.currentPreviewItemIndex = min(max(index, 0), urls.count - 1)
        if panel.isVisible {
            panel.refreshCurrentPreviewItem()
        } else {
            panel.makeKeyAndOrderFront(nil)
        }
    }

    nonisolated func numberOfPreviewItems(in panel: QLPreviewPanel!) -> Int {
        items.count
    }

    nonisolated func previewPanel(_ panel: QLPreviewPanel!, previewItemAt index: Int)
        -> (any QLPreviewItem)!
    {
        items.indices.contains(index) ? items[index] as NSURL : nil
    }
}
