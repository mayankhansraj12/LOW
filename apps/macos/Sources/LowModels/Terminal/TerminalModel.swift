import Foundation
import LowClient
import LowProtocol
import Observation

/// The terminal view of one session (ui-spec 6.2): the grid built from `term.frame`s, and
/// what the user does in it, sent to the host in order.
///
/// The view calls `fit(_:)` with what fits its area: the first call opens the terminal view
/// (`term.open`), later ones resize it (`term.resize`) at most ten times a second while a
/// drag lasts. `leave()` closes it (`term.close`). Keys, text, pastes and wheel movement go
/// out as `term.input`, one call after another, so the terminal program sees them in the
/// order they were made.
@MainActor @Observable public final class TerminalModel: SessionPart {
    public private(set) var cols = 0
    public private(set) var rows = 0
    /// nil: the cursor is hidden.
    public private(set) var cursor: TermCursor?
    /// Rows by `y`; rows not present are blank.
    public private(set) var lines: [Int: TermLine] = [:]
    /// A `term.open` has answered and no `term.close` followed.
    public private(set) var isOpen = false
    /// Text an input method is composing, drawn at the cursor until it is committed.
    public var composing = ""
    /// Cells picked by a drag, or Select all.
    public var selection: TermSelection?
    @ObservationIgnored public private(set) var seq = 0
    /// The session's folder: dropped files inside it are mentioned by relative path.
    @ObservationIgnored public private(set) var cwd = ""

    /// The shortest time between two resizes while the area changes size (6.2: ten a second).
    public static let resizeInterval: Duration = .milliseconds(100)

    /// Set by the app: its terminal views may show the terminal's launch animation (ui-spec
    /// 6.14). Off in the self-test and the demo. The host plays it once a run, when
    /// `[ui] intro` says it is due.
    @ObservationIgnored public var introAllowed = false
    /// Set by the view: reduce motion is on (the system's, the app's, low-memory mode).
    @ObservationIgnored public var still = false
    /// How long after an open that offered the launch a click is sent to end it.
    public static let introWindow: Duration = .seconds(3)
    @ObservationIgnored private var introUntil: Duration?

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    /// What goes to the host, in order.
    private enum Work {
        case open(TermGridSize)
        case resize(TermGridSize)
        case input(TermInput)
        case close
    }

    @ObservationIgnored private var work: [Work] = []
    @ObservationIgnored private var pump: Task<Void, Never>?
    /// The view is on screen and wants the terminal view open.
    @ObservationIgnored private var active = false
    /// The size the area has room for, and the last one asked of the host.
    @ObservationIgnored private var wanted: TermGridSize?
    @ObservationIgnored private var requested: TermGridSize?
    @ObservationIgnored private var lastResize: Duration?
    @ObservationIgnored private var deferredResize: Task<Void, Never>?
    /// Wheel movement not yet a whole line.
    @ObservationIgnored private var wheel: Double = 0

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
    }

    // MARK: Opening, sizing, closing

    /// The area has room for `size`: open the terminal view at that size, or resize it. A
    /// size under 20 x 5 changes nothing; the view says to make the window larger.
    public func fit(_ size: TermGridSize) {
        guard size.fits else { return }
        wanted = size
        guard active else {
            active = true
            requested = size
            lastResize = env.ticker.now()
            enqueue(.open(size))
            return
        }
        resizeIfNeeded()
    }

    /// The view left the screen (the rich view, another session): close the terminal view.
    /// The grid keeps its last picture until the next open.
    public func leave() {
        guard active else { return }
        active = false
        deferredResize?.cancel()
        deferredResize = nil
        wanted = nil
        requested = nil
        lastResize = nil
        composing = ""
        selection = nil
        wheel = 0
        isOpen = false
        enqueue(.close)
    }

    /// Wait until everything sent so far has been answered.
    public func idle() async {
        while let pump { await pump.value }
    }

    /// A resize is waiting for its turn (at most ten a second).
    public var resizePending: Bool { deferredResize != nil }

    /// Wait for a resize waiting for its turn to be sent and answered. (Tests, after moving
    /// a `ManualTicker` on.)
    public func resizeSent() async {
        while let deferredResize { await deferredResize.value }
        await idle()
    }

    private func resizeIfNeeded() {
        guard active, let wanted, wanted != requested, deferredResize == nil else { return }
        let ticker = env.ticker
        let now = ticker.now()
        if let last = lastResize, now - last < Self.resizeInterval {
            let due = last + Self.resizeInterval
            deferredResize = Task { [weak self] in
                await ticker.sleep(until: due)
                guard !Task.isCancelled, let self else { return }
                self.deferredResize = nil
                self.resizeIfNeeded()
            }
            return
        }
        lastResize = now
        requested = wanted
        enqueue(.resize(wanted))
    }

    /// `term.open` at a size, answered by a full frame. (Tests and callers that wait.)
    public func open(cols: Int, rows: Int) async throws {
        apply(try await client.termOpen(session, cols: cols, rows: rows))
        isOpen = true
    }

    /// `term.close`, waiting for the answer.
    public func close() async {
        if active {
            leave()
        } else {
            isOpen = false
            enqueue(.close)
        }
        await idle()
    }

    public func resize(cols: Int, rows: Int) async throws {
        try await client.termResize(session, cols: cols, rows: rows)
    }

    // MARK: Input

    /// Send one input now, waiting for the answer.
    public func send(_ input: TermInput) async throws {
        if let link = try await client.termInput(session, input) { onLink?(link) }
    }

    /// Set by the session: the app's page an input asked for (`/settings`, `/config`,
    /// `/models` in the terminal program), in `session.send`'s shape.
    @ObservationIgnored public var onLink: (@MainActor (SendResult) -> Void)?

    /// Send one input after those before it. A key or text clears the selection.
    public func input(_ input: TermInput) {
        switch input {
        case .key, .text, .paste: selection = nil
        case .scroll, .click: break
        }
        enqueue(.input(input))
    }

    /// A click on a cell: while the launch may be playing, it goes to the host, which ends
    /// the launch; otherwise it stays here.
    public func click(_ cell: TermCursor) {
        guard let until = introUntil, env.ticker.now() < until else {
            introUntil = nil
            return
        }
        input(.click(cell))
    }

    /// Text inserted at once (Mod+V, the context menu's Paste).
    public func paste(_ text: String) {
        guard !text.isEmpty else { return }
        input(.paste(text))
    }

    /// Wheel or trackpad movement in lines, positive up; parts of a line add up.
    public func scroll(lines: Double) {
        guard lines.isFinite else { return }
        wheel += lines
        let whole = Int(wheel.rounded(.towardZero))
        guard whole != 0 else { return }
        wheel -= Double(whole)
        input(.scroll(whole))
    }

    /// Set by the app: files dropped past the ten taken, for the toast (7.4).
    @ObservationIgnored public var onLeftOut: (@MainActor (Int) -> Void)?

    /// Files dropped on the grid: pasted as `@path` mentions (6.2, 7.4), relative to the
    /// project when inside it, absolute otherwise; ten at most, as in the composer.
    public func mention(_ paths: [String]) {
        let mentions = paths.prefix(ComposerModel.mentionLimit).map { "@" + relative($0) }
        guard !mentions.isEmpty else { return }
        if paths.count > mentions.count { onLeftOut?(paths.count - mentions.count) }
        paste(mentions.joined(separator: " ") + " ")
    }

    func relative(_ path: String) -> String {
        guard !cwd.isEmpty else { return path }
        let root = cwd.hasSuffix("/") ? cwd : cwd + "/"
        return path.hasPrefix(root) ? String(path.dropFirst(root.count)) : path
    }

    // MARK: Selection and the clipboard

    /// Mod+C, and Copy in the context menu: the selection to the clipboard.
    @discardableResult
    public func copySelection() -> Bool {
        guard let text = selectedText else { return false }
        env.clipboard.copy(text)
        return true
    }

    /// Mod+V, and Paste in the context menu: the clipboard's text as one paste.
    public func pasteClipboard() {
        if let text = env.clipboard.text() { paste(text) }
    }

    public var canPaste: Bool { !(env.clipboard.text() ?? "").isEmpty }

    public func selectAll() {
        guard cols > 0, rows > 0 else { return }
        selection = TermSelection(
            anchor: TermCursor(x: 0, y: 0), head: TermCursor(x: cols - 1, y: rows - 1))
    }

    /// The selected cells as text: rows in reading order, each without trailing blanks.
    public var selectedText: String? {
        guard let selection else { return nil }
        let (start, end) = selection.ordered
        guard start.y < rows else { return nil }
        let rowsText = (max(start.y, 0)...min(end.y, rows - 1)).map { y -> String in
            guard let range = selection.columns(row: y, cols: cols) else { return "" }
            let cells = TermRow.cells(lines[y], cols: cols)[range]
            var row = cells.compactMap { $0 }.joined()
            while row.hasSuffix(" ") { row.removeLast() }
            return row
        }
        let text = rowsText.joined(separator: "\n")
        return text.isEmpty ? nil : text
    }

    // MARK: Frames

    public func apply(_ frame: TermFrame) {
        guard frame.full || frame.seq > seq else { return }
        seq = frame.seq
        if cols != frame.cols { cols = frame.cols }
        if rows != frame.rows { rows = frame.rows }
        if cursor != frame.cursor { cursor = frame.cursor }
        if frame.full {
            var fresh: [Int: TermLine] = [:]
            for line in frame.lines where !line.runs.isEmpty { fresh[line.y] = line }
            if fresh != lines { lines = fresh }
        } else {
            for line in frame.lines where lines[line.y] != line {
                if line.runs.isEmpty { lines[line.y] = nil } else { lines[line.y] = line }
            }
        }
    }

    /// The grid as plain text, one line per row, wide graphemes once (for the accessible
    /// value and the tests).
    public var text: String {
        (0..<rows).map { TermRow.text(lines[$0], cols: cols) }.joined(separator: "\n")
    }

    // MARK: SessionPart

    public func reset(_ state: SessionState) {
        cwd = state.cwd
    }

    public func apply(_ update: SessionUpdate) {}

    // MARK: The queue

    private func enqueue(_ item: Work) {
        work.append(item)
        guard pump == nil else { return }
        pump = Task { [weak self] in
            while let next = self?.takeNext() { await self?.perform(next) }
        }
    }

    private func takeNext() -> Work? {
        guard !work.isEmpty else {
            pump = nil
            return nil
        }
        return work.removeFirst()
    }

    private func perform(_ item: Work) async {
        switch item {
        case .open(let size):
            let intro = introAllowed && !still
            if intro { introUntil = env.ticker.now() + Self.introWindow }
            guard
                let frame = try? await client.termOpen(
                    session, cols: size.cols, rows: size.rows, intro: intro)
            else { return }
            apply(frame)
            if active { isOpen = true }
        case .resize(let size):
            try? await client.termResize(session, cols: size.cols, rows: size.rows)
        case .input(let input):
            // `not_attached` once the session closed: the grid keeps its last picture.
            if let link = try? await client.termInput(session, input) { onLink?(link) }
        case .close:
            try? await client.termClose(session)
        }
    }
}
