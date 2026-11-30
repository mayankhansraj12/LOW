import Foundation
import LowClient
import LowProtocol

// The Context tab's files (plan-attachments 7.12): what each file of the chat takes of the
// model's context now, asked of `attach.plan` when the tab shows and when the files change
// while it does.
extension InspectorModel {
    /// Take the files of cells: all of them on a reset, else the ones put.
    func takeFiles(_ cells: [Cell], reset: Bool = false) {
        var cards = reset ? [] : fileCards
        for card in cells.flatMap({ $0.files ?? [] }) {
            if let i = cards.firstIndex(where: { $0.handle == card.handle }) {
                cards[i] = card
            } else {
                cards.append(card)
            }
        }
        guard cards != fileCards else { return }
        fileCards = cards
        if isShown, tab == .context { loadContextFiles() }
    }

    /// Ask what the chat's files take now, for the Context tab.
    func loadContextFiles() {
        let cards = fileCards
        guard !cards.isEmpty else {
            if contextFiles != nil { contextFiles = nil }
            return
        }
        let live = cards.filter { $0.state == nil }
        let local = isLocal
        let filesBytes = status?.meter.filesBytes
        let inputs = status?.inputs
        // The list shows at once; the tokens follow.
        if contextFiles == nil {
            contextFiles = ContextFiles.of(
                cards, plans: nil, total: nil, filesBytes: filesBytes, local: local, inputs: inputs)
        }
        work.append(
            Task { [weak self] in
                guard let self else { return }
                let planned =
                    live.isEmpty
                    ? nil
                    : try? await client.plan(
                        session, files: live.map { FileSend(blob: $0.blob, name: $0.name) })
                guard fileCards == cards else { return }
                let files = ContextFiles.of(
                    cards, plans: planned?.plans, total: planned?.total, filesBytes: filesBytes,
                    local: local, inputs: inputs)
                if files != contextFiles { contextFiles = files }
            })
    }

    /// A row of the list: the transcript scrolls to the message.
    public func goToMessage(_ card: FileCard) {
        guard let h = Handle(card.handle) else { return }
        onReveal?(Handle(turn: h.turn).description)
    }

    /// "Remove from LOW…" on a row, once the user said so.
    public func removeFromLow(_ card: FileCard) async {
        try? await client.removeFile(blob: card.blob)
    }

    /// Paths for Quick Look of the chat's files, from `card` (`attach.preview`).
    public func previewItems() async -> [(card: FileCard, url: URL)] {
        var out: [(card: FileCard, url: URL)] = []
        for card in fileCards where card.state == nil {
            if let path = try? await client.previewPath(blob: card.blob, name: card.name) {
                out.append((card, URL(fileURLWithPath: path)))
            }
        }
        return out
    }
}
