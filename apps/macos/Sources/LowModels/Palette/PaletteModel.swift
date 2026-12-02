import Foundation
import LowClient
import LowProtocol
import Observation

/// The command palette (Mod+K, ui-spec 6.6): sessions, actions, slash commands, projects
/// and settings, filtered as the user types. It lives while it is open (`AppModel.palette`)
/// and searches a catalog built when it opened. What the user chooses goes to `onChoose`;
/// the palette never runs anything itself.
@MainActor @Observable public final class PaletteModel: AppPart {
    /// What the input holds. A new query puts the first row under the arrow keys.
    public var query = "" {
        didSet { if query != oldValue && !quiet { refresh(keepCurrent: false) } }
    }
    /// What it searches.
    public var catalog = PaletteCatalog() {
        didSet { refresh(keepCurrent: true) }
    }
    /// The rows, in groups.
    public private(set) var groups: [PaletteGroup] = []
    /// The row the arrow keys are on.
    public private(set) var currentID: PaletteItem.ID?
    /// The step an action continued with, named by the chip in the input.
    public private(set) var step: PaletteStep?

    /// Carries out a chosen row. The palette has closed by then.
    @ObservationIgnored public var onChoose: (@MainActor (PaletteItem.Target) -> Void)?
    /// Closes the palette (Esc, a click on the scrim, the shortcut that opened it, a choice).
    @ObservationIgnored public var onClose: (@MainActor () -> Void)?
    /// Shows a theme while the arrow keys move through the themes; nil puts back the one in
    /// effect.
    @ObservationIgnored public var onPreview: (@MainActor (String?) -> Void)?

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    /// The query from before the step, for going back.
    @ObservationIgnored private var queryBeforeStep = ""
    /// The theme on show while moving through the themes.
    @ObservationIgnored private var previewed: String?
    /// Set while the model changes the query itself and refreshes on its own terms.
    @ObservationIgnored private var quiet = false
    /// The user moved off the first row since the list last changed: a refresh of the
    /// catalog keeps their row; otherwise the first row stays current.
    @ObservationIgnored private var moved = false

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        refresh(keepCurrent: false)
    }

    /// Every row, top to bottom.
    public var items: [PaletteItem] { groups.flatMap(\.items) }

    /// The row the arrow keys are on.
    public var current: PaletteItem? {
        currentID.flatMap { id in items.first { $0.id == id } }
    }

    /// The single row shown when nothing matches, or nil.
    public var nothingMatches: String? {
        guard groups.isEmpty else { return nil }
        return PaletteModel.nothingMatches(query, step: step)
    }

    // MARK: - Keys

    /// Down: the next row, from the last to the first.
    public func moveDown() { move(by: 1, wrapping: true) }

    /// Up: the previous row, from the first to the last.
    public func moveUp() { move(by: -1, wrapping: true) }

    /// Page Down: `rows` further, stopping at the last.
    public func pageDown(_ rows: Int) { move(by: max(1, rows), wrapping: false) }

    /// Page Up: `rows` back, stopping at the first.
    public func pageUp(_ rows: Int) { move(by: -max(1, rows), wrapping: false) }

    /// Put a row under the arrow keys.
    public func highlight(_ id: PaletteItem.ID) {
        guard items.contains(where: { $0.id == id }) else { return }
        moved = true
        setCurrent(id)
    }

    /// Enter: run the row under the arrow keys.
    public func choose() {
        guard let current else { return }
        choose(current)
    }

    /// Run a row (Enter, or a click). An action with a step goes on to its choices; any
    /// other row closes the palette, then goes to `onChoose`.
    public func choose(_ item: PaletteItem) {
        if case .action(let id) = item.target,
            let action = catalog.actions.first(where: { $0.id == id }), let next = action.step
        {
            enter(next)
            return
        }
        // A chosen theme stays: the preview is not undone.
        previewed = nil
        onClose?()
        onChoose?(item.target)
    }

    /// Go straight to an action's choices (`/theme` without a name: the themes).
    public func begin(_ step: PaletteStep) {
        enter(step)
    }

    /// Backspace in an empty input: back from a step to the list it came from. False when
    /// there is no step to leave, so the key does what it always does.
    @discardableResult
    public func back() -> Bool {
        guard step != nil, query.isEmpty else { return false }
        endPreview()
        step = nil
        setQuietly(queryBeforeStep)
        refresh(keepCurrent: false)
        return true
    }

    /// Esc, a click on the scrim, or the shortcut that opened it: close without choosing.
    public func close() {
        endPreview()
        onClose?()
    }

    // MARK: - Host events

    /// Keeps the states and titles of listed sessions current while the palette is open.
    public func apply(_ event: HostEvent) {
        guard case .app(let e) = event else { return }
        switch e {
        case .status(let id, let status, _, _):
            update(id) { $0.status = status }
        case .titled(let id, let title):
            update(id) { $0.title = title }
        default:
            break
        }
    }

    // MARK: - Private

    private func update(_ id: SessionID, _ change: (inout PaletteSession) -> Void) {
        guard let i = catalog.sessions.firstIndex(where: { $0.id == id }) else { return }
        change(&catalog.sessions[i])
    }

    private func enter(_ next: PaletteStep) {
        queryBeforeStep = query
        step = next
        setQuietly("")
        // Start on the value in effect, if the step has one.
        let groups = PaletteModel.results(for: "", in: catalog, step: next)
        refresh(
            keepCurrent: false, preferring: groups.flatMap(\.items).first(where: \.isCurrent)?.id)
    }

    private func setQuietly(_ text: String) {
        quiet = true
        query = text
        quiet = false
    }

    private func refresh(keepCurrent: Bool, preferring preferred: PaletteItem.ID? = nil) {
        groups = PaletteModel.results(for: query, in: catalog, step: step)
        let ids = items.map(\.id)
        if let preferred, ids.contains(preferred) {
            moved = true
            setCurrent(preferred)
        } else if keepCurrent, moved, let currentID, ids.contains(currentID) {
            setCurrent(currentID)
        } else {
            moved = false
            setCurrent(ids.first)
        }
    }

    private func move(by offset: Int, wrapping: Bool) {
        let ids = items.map(\.id)
        guard !ids.isEmpty else { return }
        moved = true
        let at = currentID.flatMap { ids.firstIndex(of: $0) } ?? (offset > 0 ? -1 : ids.count)
        let next =
            wrapping
            ? ((at + offset) % ids.count + ids.count) % ids.count
            : min(max(at + offset, 0), ids.count - 1)
        setCurrent(ids[next])
    }

    private func setCurrent(_ id: PaletteItem.ID?) {
        if currentID != id { currentID = id }
        guard step == .theme, let item = current, case .option(_, let theme) = item.target,
            theme != previewed
        else { return }
        previewed = theme
        onPreview?(theme)
    }

    private func endPreview() {
        guard previewed != nil else { return }
        previewed = nil
        onPreview?(nil)
    }
}
