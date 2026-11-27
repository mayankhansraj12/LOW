import Foundation
import LowProtocol
import Observation

/// The order sessions were put on screen, the most recent first. It is kept in `Defaults`,
/// so the switcher and the palette's "Recent" have it after a restart; sessions never shown
/// follow by their last write (`PaletteCatalog.byRecentUse`).
public enum SessionHistory {
    /// The `Defaults` key.
    public static let key = "sessions.recent"
    /// How many sessions it remembers.
    public static let kept = 50

    /// The sessions, the most recent first.
    @MainActor public static func load(_ defaults: any Defaults) -> [SessionID] {
        defaults.value([SessionID].self, forKey: key) ?? []
    }

    /// A session came on screen: it moves to the front.
    @MainActor public static func use(_ id: SessionID, in defaults: any Defaults) {
        var ids = load(defaults)
        ids.removeAll { $0 == id }
        ids.insert(id, at: 0)
        defaults.setValue(Array(ids.prefix(kept)), forKey: key)
    }

    /// A session left the lists (archived, removed): it is forgotten.
    @MainActor public static func forget(_ id: SessionID, in defaults: any Defaults) {
        let ids = load(defaults)
        guard ids.contains(id) else { return }
        defaults.setValue(ids.filter { $0 != id }, forKey: key)
    }
}

/// The session switcher (Ctrl+Tab held, ui-spec 6.6): the nine most recently used
/// sessions, the one on screen first, with the one before it under the arrow keys. Each
/// further Tab moves down and Shift+Tab up, round the ends; releasing Ctrl opens the row
/// under the arrow keys. The list is drawn only once Ctrl has been held `revealAfter`, so a
/// quick Ctrl+Tab goes straight to the previous session and draws nothing.
@MainActor @Observable public final class SwitcherModel {
    /// How long Ctrl must be held before the list is drawn.
    public static let revealAfter: Duration = .milliseconds(150)

    public let rows: [PaletteSession]
    /// The row under the arrow keys.
    public private(set) var index: Int
    /// Ctrl has been held long enough: the list is drawn.
    public private(set) var isShown = false

    /// - Parameters:
    ///   - sessions: every session by recent use (`PaletteCatalog.byRecentUse`).
    ///   - current: the session on screen, which leads the list.
    ///   - backwards: opened with Ctrl+Shift+Tab, which starts on the last row.
    public init(sessions: [PaletteSession], current: SessionID?, backwards: Bool = false) {
        let first = sessions.first { $0.id == current }
        let others = sessions.filter { $0.id != current }
        rows = Array(((first.map { [$0] } ?? []) + others).prefix(PaletteLimits.switcher))
        if backwards {
            index = max(rows.count - 1, 0)
        } else {
            index = first != nil && rows.count > 1 ? 1 : 0
        }
    }

    /// The switcher of a catalog: its sessions by recent use, the current one first.
    public convenience init(_ catalog: PaletteCatalog, backwards: Bool = false) {
        self.init(sessions: catalog.byRecentUse, current: catalog.current, backwards: backwards)
    }

    /// The session under the arrow keys.
    public var highlighted: PaletteSession? {
        rows.indices.contains(index) ? rows[index] : nil
    }

    /// Tab: the next row, from the last to the first.
    public func next() {
        guard !rows.isEmpty else { return }
        index = (index + 1) % rows.count
    }

    /// Shift+Tab: the previous row, from the first to the last.
    public func previous() {
        guard !rows.isEmpty else { return }
        index = (index - 1 + rows.count) % rows.count
    }

    /// Ctrl is still held after `revealAfter`: draw the list.
    public func reveal() {
        isShown = true
    }

    /// Ctrl was released: the session to open, or nil when it is the one on screen already
    /// (or there is none).
    public func release(current: SessionID?) -> SessionID? {
        guard let id = highlighted?.id, id != current else { return nil }
        return id
    }
}
