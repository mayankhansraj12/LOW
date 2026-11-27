import Foundation
import LowClient
import LowProtocol
import Observation

/// The cells the app holds: a contiguous run of indices ending at the newest cell, grown
/// backwards by paging. `cells` changes only on append, truncate and paging; streaming
/// changes one `CellModel`. (Package S3.)
@MainActor @Observable public final class TranscriptModel: SessionPart {
    public private(set) var cells: [CellModel] = []
    /// Cells in the whole session.
    public private(set) var totalCells = 0
    public var showThinking: Bool

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
        showThinking = env.info.showThinking
    }

    /// The index of the first cell held (`totalCells` when none are).
    public var firstIndex: Int { cells.first?.index ?? totalCells }
    public var hasEarlier: Bool { firstIndex > 0 }

    public func cell(at index: Int) -> CellModel? {
        let i = index - firstIndex
        return cells.indices.contains(i) ? cells[i] : nil
    }

    public func reset(_ state: SessionState) {
        totalCells = state.totalCells
        cells = state.cells.map(CellModel.init)
    }

    public func apply(_ update: SessionUpdate) {
        if let n = update.truncate { truncate(n) }
        for patch in update.cells { apply(patch) }
    }

    private func truncate(_ n: Int) {
        if n <= firstIndex {
            cells.removeAll()
        } else if n - firstIndex < cells.count {
            cells.removeLast(cells.count - (n - firstIndex))
        }
        totalCells = min(totalCells, n)
    }

    private func apply(_ patch: CellPatch) {
        switch patch {
        case .put(let cell):
            if let model = self.cell(at: cell.index) {
                model.put(cell)
            } else if cell.index == firstIndex + cells.count {
                cells.append(CellModel(cell))
            }
            totalCells = max(totalCells, cell.index + 1)
        case .append(let index, let version, let text):
            cell(at: index)?.append(text, version: version)
        case .blocks(let index, let version, let from, let blocks, let textLen, let streaming):
            cell(at: index)?.replaceBlocks(
                from: from, with: blocks, textLen: textLen, streaming: streaming,
                version: version)
        case .meta(let index, let version, let streaming, let summary, let elapsedMs):
            cell(at: index)?.meta(
                streaming: streaming, summary: summary, elapsedMs: elapsedMs, version: version)
        case .unknown:
            break
        }
    }

    /// "Show earlier": fetch up to `limit` cells before the first one held.
    public func loadEarlier(limit: Int = 100) async throws {
        guard hasEarlier else { return }
        let first = firstIndex
        let older = try await client.cells(session, before: first, limit: limit)
            .filter { $0.index < first }
            .sorted { $0.index < $1.index }
        guard first == firstIndex, !older.isEmpty else { return }
        cells.insert(contentsOf: older.map(CellModel.init), at: 0)
    }

    /// The full text of a cell (tool output, an assistant's markdown).
    public func fullText(of index: Int) async throws -> String {
        try await client.cellText(session, index: index)
    }
}
