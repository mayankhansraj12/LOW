import AppKit
import LowModels
import SwiftUI

// Keeping the place read across a page (ui-spec 7.6, 5.19 "Earlier history"; plan 3.3), and
// across a kept screen hidden and shown again (7.8, G6).
//
// Earlier cells are fetched by the model and staged; the mounted view commits them. Before
// it does, the tracker remembers the place read: the rows laid out, each one's top in the
// column and where it was in the view. Then, for as long as the layout keeps moving, it
// moves the view by exactly as much as those rows moved in the content: added to where the
// view is now, so the user's own scrolling meanwhile (a wheel turning, momentum) stands.
// The lazy stack places a page's rows more than once: in the page's own layout the rows
// near the view stay close to where they were while the column takes the page's whole
// height, and the layout after it puts every row where the stack's estimates say. So the
// first look waits for the page's layout to be over. A page goes in piece by piece, each
// moving what is read by well under a view (`pieceLimit`), so that the rows read stay laid
// out through its layout and say exactly how far they went: put in at once, a page of
// hundreds of cells pushes them out of the layout, and finding them again costs the stack
// a long walk over rows it must measure. Where a remembered row's move agrees with the
// column's growth to within a view, the view moves by it; else, or with none laid out, by
// the column's growth. After the first look the view only follows the rows' later
// reports, so the user's wheel is never fought; a remembered row that leaves later says
// nothing, and nothing is ever scrolled to. While pieces remain, the next goes in as soon
// as the first look is done; after the last, the hold ends once the layout has been still
// for `rebaseQuiet`, at most `rebaseLongest` or `rebaseMostMoves` moves. Where SwiftUI kept
// the place itself, nothing moves. A view that follows the end holds the end instead, and
// takes a page whole. A trim and the top sentinel leaving are the same.
//
// A kept screen hidden (another session shown) cannot be scrolled; whatever lays it out
// meanwhile, it is shown again where it was: the place is remembered when it is hidden,
// the rows read are held there while hidden, and the first look after it is shown puts
// them back where they were (with none laid out, the view goes where it was last held,
// moved by what the column grew since).

/// The layout a row's top was reported in: the view's top in the content as the row saw
/// it. The lazy stack keeps some rows it no longer places (thousands of points from the
/// view) and reports nothing more of them, so their last tops are stale; every row it
/// places reports as the view scrolls. A row whose last report was made at another offset
/// than the latest one is not where it says. (The column's height would tell too, but
/// reading it in every row ties each row to the stack's size, which costs a layout pass.)
struct RowLayout: Equatable, Sendable {
    let offset: CGFloat

    func same(_ other: RowLayout?) -> Bool {
        guard let other else { return true }
        return abs(offset - other.offset) <= 0.5
    }
}

/// What a row reports of itself each layout it is placed in.
struct RowPlace: Equatable, Sendable {
    /// Its top in the column.
    let top: CGFloat
    /// The layout it was placed in.
    let layout: RowLayout
    /// Its height.
    var height: CGFloat = 0
}

/// Where a transcript's view was: the rows laid out, each one's top in the column and in
/// the view, and the view's top.
struct Place: Equatable {
    /// Where each row's top was in the view: 0 at the view's top edge, growing downwards.
    let views: [Int: Double]
    /// Each row's top in the column.
    let tops: [Int: CGFloat]
    /// The row the place is held by: the first whose top was at or below the view's top
    /// edge (else the one nearest above it), as a reader reads.
    let anchor: Int?
    /// The scroll view's offset less the samples' (a constant inset, 0 in a plain window):
    /// a move is worked out in the scroll view's terms and recognised in the samples'.
    let inset: Double
    /// The view's top in the content, as the scroll view had it.
    let offset: Double
    /// The column's height.
    let height: CGFloat?
}

extension Place {
    /// Where the scroll view must have the view's top for `row`, whose top is `top` in
    /// the column now, to be where it was in this place.
    @MainActor func offsetToShow(_ row: Int, top: CGFloat) -> Double {
        ScrollTracker.offset(top: top, at: views[row] ?? 0, inset: inset)
    }
}

/// The top visible block and its top in the column when it was last measured.
struct ReadRow: Equatable {
    let id: Int
    let top: CGFloat
    /// The view's top (the clip's) when `top` was taken.
    let live: Double
}

/// Where a hidden screen's view was last held, and the column's height then.
struct HiddenSync: Equatable {
    let offset: Double
    let height: CGFloat?
}

/// The place read held while cells go in or out above it, or a hidden screen comes back.
struct Rebase: Equatable {
    enum Kind: Equatable {
        /// A page or trim committed by the view.
        case page
        /// A kept screen shown again: nobody scrolled it while it was hidden.
        case back
    }

    let kind: Kind
    /// The view followed the end when it began: the end is held, not a row.
    let end: Bool
    /// The place when it began (for `back`, when the screen was hidden).
    let place: Place
    /// Tells a stale timer from this rebase's.
    let serial: Int
    /// How far the remembered rows have moved in the content, as far as the view has
    /// followed them.
    var shift = 0.0
    /// The first look, once the page's own layout is over, is still to come.
    var first = true
    /// For `back`: where the view was last held while hidden, and the column's height then.
    var sync: HiddenSync?
    /// For `page`: the cells this piece put in, and whether more of the page waits.
    var pieceCells = 0
    var morePieces = false
    /// The tracker's moves so far.
    var moves = 0
}

extension ScrollTracker {
    /// A rebase ends once the layout has been still this long (and after this long when
    /// nothing was laid out to hold).
    static let rebaseQuietTime: Duration = .milliseconds(120)
    /// A rebase that keeps moving ends after this long anyway...
    static let rebaseLongestTime: Duration = .seconds(1)
    /// ...or after this many moves.
    static let rebaseMostMoves = 8

    /// Where the scroll view must have the view's top for a row whose top is `top` in the
    /// column to be `at` in the view.
    static func offset(top: CGFloat, at: Double, inset: Double) -> Double {
        Double(TranscriptColumn.edge + top) - at + inset
    }

    /// Where a row whose top is `top` in the column is in the view, with the scroll view's
    /// offset `live`.
    static func view(top: CGFloat, live: Double, inset: Double) -> Double {
        Double(TranscriptColumn.edge + top) - (live - inset)
    }

    /// The row read first among `views` (where rows are in the view): the first at or
    /// below the view's top edge, else the one nearest above it.
    static func anchor(_ views: [Int: Double]) -> Int? {
        views.filter { $0.value >= 0 }.min { ($0.value, $0.key) < ($1.value, $1.key) }?.key
            ?? views.max { ($0.value, -$0.key) < ($1.value, -$1.key) }?.key
    }

    /// The move a page's first look makes: how far the rows read moved in the content.
    /// `row` is how far the remembered row laid out moved, which is exact; with none laid
    /// out, `grew`, how much the column grew, stands in. The column is no measure of the
    /// rows read while one is laid out: the stack estimates rows it has not laid out anew
    /// as it measures others, above the view and below it.
    static func firstShift(row: Double?, grew: Double?) -> Double? {
        if let row { return row }
        guard let grew, abs(grew) > ScrollSample.epsilon else { return nil }
        return grew
    }

    /// Whether the scroll view already moved the view by `shift` (it `moved` that much
    /// since the place was taken): the place was kept, within a point or 1 % of a page.
    static func kept(_ shift: Double, moved: Double) -> Bool {
        abs(moved - shift) <= max(1, abs(shift) / 100)
    }

    /// The view's top in the content now: the clip view's, else the last sample's.
    var liveOffset: Double? {
        if let scrollView, let document = scrollView.documentView {
            let clip = scrollView.contentView.bounds
            return Double(
                document.isFlipped
                    ? clip.origin.y : document.frame.height - clip.height - clip.origin.y)
        }
        return sample?.offset
    }

    /// Where the view is now: the rows laid out, with their tops in the column and in the
    /// view.
    func currentPlace() -> Place {
        let live = liveOffset ?? 0
        let inset = live - (sample?.offset ?? live)
        var views: [Int: Double] = [:]
        var placeTops: [Int: CGFloat] = [:]
        for id in shown where placed(id) {
            guard let top = tops[id] else { continue }
            views[id] = ScrollTracker.view(top: top, live: live, inset: inset)
            placeTops[id] = top
        }
        return Place(
            views: views, tops: placeTops, anchor: ScrollTracker.anchor(views), inset: inset,
            offset: live, height: content?.height)
    }

    /// A page or trim is about to go in: remember the place read (or, `following`, that the
    /// end is held).
    func beginRebase(following: Bool) {
        begin(.page, following: following, from: currentPlace())
    }

    /// The screen was hidden (another session shown): where it is now is where it comes
    /// back to. A rebase under way stops; until it is shown, its samples move nothing and
    /// change no following (`TranscriptScroller.measured`).
    func screenHidden() {
        cancelRebase()
        let place = currentPlace()
        hiddenAt = place
        hiddenSync = HiddenSync(offset: place.offset, height: place.height)
        note("hidden: " + words(place))
    }

    /// The screen is shown again: the rows read go back where they were when it was hidden
    /// (or, `following`, the view onto the end), and are held there while it settles.
    func screenShown(following: Bool) {
        guard let place = hiddenAt else { return }
        hiddenAt = nil
        begin(.back, following: following, from: place)
        rebase?.sync = hiddenSync
        hiddenSync = nil
        if !following { holdLater() }
        nudgeIfBlank(rowsExist: rowsExist?() ?? false)
    }

    private func begin(_ kind: Rebase.Kind, following: Bool, from place: Place) {
        rebaseSerial &+= 1
        rebase = Rebase(kind: kind, end: following, place: place, serial: rebaseSerial)
        // Placements worked out before it are in the old content's terms.
        placements = []
        if kind == .page { probe?.rebaseBegan() }
        note(
            "rebase (\(kind == .page ? "a page" : "shown again")): "
                + (following ? "holding the end" : "holding " + words(place)))
        let serial = rebaseSerial
        let longest = rebaseLongest
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: longest)
            guard let self, let rebase = self.rebase, rebase.serial == serial else { return }
            self.note("rebase: still moving after \(longest), \(rebase.moves) moves: ends")
            self.finishRebase()
        }
        restartQuiet()
    }

    private func words(_ place: Place) -> String {
        let f = { (v: Double) in String(format: "%.1f", v) }
        let anchor = place.anchor.map { "row \($0) at \(f(place.views[$0]!))" } ?? "no row"
        return "\(anchor) in the view (\(place.views.count) rows laid out), the view's top at "
            + f(place.offset)
    }

    /// Nothing went in or out after all, or a jump takes the view: no more holding.
    func cancelRebase() {
        rebase = nil
        settlingByRow = false
    }

    /// The view is being moved by the app (a blank view nudged, or placed by a row:
    /// `TranscriptScroller.placeByRow`): for `byRowSettle` its samples are the stack placing
    /// its rows anew, not scrolls; then the next is taken as a page's first is, and a view
    /// that follows goes onto the end.
    func settleByRow() {
        settlingByRow = true
        byRowSerial &+= 1
        let serial = byRowSerial
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: ScrollTracker.byRowSettle)
            guard let self, self.byRowSerial == serial, self.settlingByRow else { return }
            self.settlingByRow = false
            self.note("the app's move settled")
            self.finishRebase()
        }
    }

    /// A row reported its top in the column. While a rebase holds the rows, the view moves
    /// with it; the first time, once the page's own layout is over.
    func rowMoved(_ id: Int, top: CGFloat, in layout: RowLayout? = nil) {
        let moved = tops[id] != top
        tops[id] = top
        shown.insert(id)
        if let layout {
            seen[id] = layout
            latest = layout
        } else {
            seen[id] = latest
        }
        // Reported again only because the view scrolled: nothing moved.
        guard moved else { return }
        keepRead(id, top: top)
        if let hidden = hiddenAt, hidden.tops[id] != nil {
            holdHidden(hidden)
            return
        }
        guard let rebase, !rebase.end, rebase.place.tops[id] != nil else { return }
        if rebase.first {
            holdLater()
        } else {
            hold()
        }
    }

    /// A row was laid out. A remembered one coming back while a shown-again screen settles
    /// may report no new top: it is looked at once this layout is over.
    func rowShown(_ id: Int) {
        shown.insert(id)
        guard let rebase, !rebase.end, rebase.place.tops[id] != nil, rebase.kind == .back
        else { return }
        holdLater()
    }

    /// A row left the layout; its last top is kept, for when it comes back unmoved. A
    /// remembered row leaving in a page's own layout may leave none laid out: the first
    /// look, once that layout is over, then takes the column's growth.
    func rowLeft(_ id: Int) {
        shown.remove(id)
        guard let rebase, !rebase.end, rebase.first, rebase.place.tops[id] != nil else {
            return
        }
        holdLater()
    }

    private func holdLater() {
        let serial = rebaseSerial
        DispatchQueue.main.async { [weak self] in
            guard let self, self.rebase?.serial == serial else { return }
            self.hold()
        }
    }

    /// No row alive lies in the view's range, by where each was last laid out in the column
    /// and its height. The stack can keep a row alive that it no longer places (far from
    /// the view, after its column changed under it), so being alive is not enough. Where a
    /// row was last laid out holds without drawing too, though there it can be out of date
    /// (rows are not laid out again as the view moves), so this is looked at only once a
    /// jump has landed (`TranscriptScroller.afterLanding`).
    var nothingInView: Bool {
        guard let sample, sample.viewHeight > 0 else { return false }
        return !shown.contains { id in
            guard let top = tops[id] else { return true }
            let y = Double(TranscriptColumn.edge + top) - sample.offset
            let height = heights[id].map(Double.init) ?? .infinity
            return y < sample.viewHeight && y + max(height, 1) > 0
        }
    }

    /// The row is laid out and its top was reported in the latest layout: where it says.
    func placed(_ id: Int) -> Bool {
        shown.contains(id) && (seen[id].map { $0.same(latest) } ?? true)
    }

    /// The row `place` is held by now: its anchor while laid out, else the row it remembers
    /// laid out nearest it; nil with none laid out.
    func heldRow(_ place: Place) -> Int? {
        let laidOut = place.tops.keys.filter { placed($0) && tops[$0] != nil }
        if let anchor = place.anchor, laidOut.contains(anchor) { return anchor }
        guard let at = place.anchor.flatMap({ place.views[$0] }) else { return nil }
        return laidOut.min { a, b in
            (abs(place.views[a]! - at), a) < (abs(place.views[b]! - at), b)
        }
    }

    /// While the screen is hidden, the stack may lay it out anew and move the rows read
    /// (rows above them estimated again): they are kept where they were in the view, so
    /// they stay laid out and nothing seen has moved when it is shown. Nobody scrolls a
    /// hidden screen, so where they were is where they go.
    private func holdHidden(_ hidden: Place) {
        guard let live = liveOffset, let row = heldRow(hidden), let top = tops[row] else {
            return
        }
        let target = hidden.offsetToShow(row, top: top)
        hiddenSync = HiddenSync(offset: target, height: content?.height)
        guard abs(target - live) > ScrollSample.epsilon else { return }
        note("hidden: row \(row)'s top at \(top) in the column: the view's top \(live) → \(target)")
        place(at: target)
    }

    /// Moves the view with the rows read: by the anchor while it is laid out, else by the
    /// remembered row laid out nearest it. True when it moved the view.
    @discardableResult func hold() -> Bool {
        guard var rebase, !rebase.end, let live = liveOffset else { return false }
        let place = rebase.place
        guard rebase.moves < ScrollTracker.rebaseMostMoves else {
            note("rebase: \(rebase.moves) moves and still moving: ends")
            finishRebase()
            return false
        }
        let row = heldRow(place)
        // How far that row moved in the content since the place was taken.
        let moved = row.map { Double(tops[$0]! - place.tops[$0]!) }
        // With none placed, how far the piece moved the rows read, by how far a cell has moved
        // them so far: the column's growth counts rows estimated anew above and below.
        let pieceShift = cellHeight.map { $0 * Double(rebase.pieceCells) }
        if rebase.kind == .back {
            // Shown again: nobody scrolled it while hidden, so the rows read go back exactly
            // where they were in the view, however the stack laid them out meanwhile.
            if let row {
                rebase.first = false
                rebase.shift = moved ?? 0
                let target = place.offsetToShow(row, top: tops[row]!)
                return move(&rebase, to: target, from: live, "row \(row), as it was left")
            }
            guard rebase.first else {
                self.rebase = rebase
                return false
            }
            rebase.first = false
            // None of them laid out: from where the view held them last, the column's
            // growth since stands in.
            let sync = rebase.sync ?? HiddenSync(offset: place.offset, height: place.height)
            let grew = zip2(sync.height, content?.height) ?? 0
            let target = sync.offset + (abs(grew) > ScrollSample.epsilon ? grew : 0)
            note(
                "rebase: shown again with no row it remembers laid out; held last at "
                    + "\(sync.offset), the column grew \(grew) since")
            return move(&rebase, to: target, from: live, "the place it was held at")
        }
        guard rebase.first else {
            guard let row, let moved else {
                self.rebase = rebase
                return false
            }
            let delta = moved - rebase.shift
            rebase.shift = moved
            return move(&rebase, to: live + delta, from: live, "row \(row)")
        }
        rebase.first = false
        let grew = zip2(place.height, content?.height)
        // How far a cell of a page moves what is read, for the size of the next piece.
        if let moved, moved > ScrollSample.epsilon, rebase.pieceCells > 0 {
            let height = moved / Double(rebase.pieceCells)
            cellHeight = cellHeight.map { ($0 + height) / 2 } ?? height
        }
        note(
            "rebase: first look: row \(row.map(String.init) ?? "none") moved "
                + "\(moved.map { "\($0)" } ?? "-"), the column grew "
                + "\(grew.map { "\($0)" } ?? "-")")
        defer { if rebase.morePieces { endPieceLater() } }
        guard
            let shift = ScrollTracker.firstShift(
                row: moved, grew: rebase.pieceCells > 0 ? pieceShift ?? grew : grew)
        else {
            self.rebase = rebase
            return false
        }
        rebase.shift = shift
        if ScrollTracker.kept(shift, moved: live - place.offset) {
            note("rebase: the scroll view kept the place")
            self.rebase = rebase
            return false
        }
        return move(&rebase, to: live + shift, from: live, "the first look")
    }

    /// More of the page waits: this piece's hold ends on the main queue's next turn, once
    /// its first look has moved the view, and the view puts the next piece in.
    private func endPieceLater() {
        let serial = rebaseSerial
        DispatchQueue.main.async { [weak self] in
            guard let self, self.rebase?.serial == serial else { return }
            self.finishRebase()
        }
    }

    /// How many cells the next piece of a page may hold: as many as move what is read by
    /// at most `pieceShare` of the view, by how far a cell put in has moved it so far, else
    /// the content's height per cell held; at most `pieceMost`.
    func pieceLimit(cellsHeld: Int) -> Int {
        let view = Double(viewport ?? 600)
        let perCell =
            cellHeight ?? content.map { Double($0.height) / Double(max(1, cellsHeld)) } ?? 200
        let cells = Int(ScrollTracker.pieceShare * view / max(perCell, 1))
        return min(ScrollTracker.pieceMost, max(1, cells))
    }

    /// The share of the view a piece of a page may move what is read by: the rows read stay
    /// laid out through it (the topmost of them may start a little above the view).
    static let pieceShare = 0.9
    /// The most cells a piece holds.
    static let pieceMost = 100

    /// A page or piece waits: a hold whose first look is done gives way to it at once (what
    /// it holds is taken as the new one's place); one still waiting for its first look, or
    /// a screen shown again, does not. True when nothing holds any more.
    func yieldToPage() -> Bool {
        guard let rebase else { return true }
        guard rebase.kind == .page, rebase.end || !rebase.first else { return false }
        note("rebase: gives way to the next piece after \(rebase.moves) moves")
        self.rebase = nil
        return true
    }

    /// `then` to `now`, when both are known.
    private func zip2(_ then: CGFloat?, _ now: CGFloat?) -> Double? {
        guard let then, let now else { return nil }
        return Double(now - then)
    }

    /// Puts the view's top at `target` unless it is there; true when it moved.
    private func move(_ rebase: inout Rebase, to target: Double, from live: Double, _ by: String)
        -> Bool
    {
        guard abs(target - live) > ScrollSample.epsilon else {
            self.rebase = rebase
            return false
        }
        rebase.moves += 1
        self.rebase = rebase
        note("rebase: by \(by), the view's top \(live) → \(target)")
        placing(target - rebase.place.inset)
        place(at: target)
        restartQuiet()
        return true
    }

    /// A sample while a rebase runs. Holding the end, a view off it goes back onto it.
    func rebaseSampled(_ sample: ScrollSample) {
        guard let rebase, rebase.end, !userScrolling,
            abs(sample.distanceFromEnd) > ScrollSample.epsilon
        else { return }
        self.rebase?.moves += 1
        note("rebase: \(sample.distanceFromEnd) from the end: onto it")
        if !placeAtEnd() { placer?(max(0, sample.contentHeight - sample.viewHeight)) }
        restartQuiet()
    }

    /// The layout has to be still for `rebaseQuiet` from now before the rebase ends; then
    /// it is looked at once more.
    func restartQuiet() {
        quietSerial &+= 1
        let serial = quietSerial
        let quiet = rebaseQuiet
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: quiet)
            guard let self, self.quietSerial == serial, let rebase = self.rebase else { return }
            if !rebase.end, self.hold() { return }
            self.note("rebase: still, after \(rebase.moves) moves: ends")
            self.finishRebase()
        }
    }

    /// The rebase is over: the next sample replaces the follow machine's geometry, and the
    /// view is measured once more on the main queue's next turn so that one comes.
    func finishRebase() {
        rebase = nil
        rebasedNext = true
        let ended = rebaseEnded
        DispatchQueue.main.async { ended?() }
    }

    private func note(_ text: String) {
        probe?.rebaseNote(tag.isEmpty ? text : tag + " " + text)
    }

    /// Puts the view's top at `y` in the content at once: through the clip view, else by
    /// `placer` (macOS 15's `ScrollPosition`), the app's own move either way.
    func place(at y: Double) {
        guard let scrollView, let document = scrollView.documentView else {
            placer?(y)
            return
        }
        let clip = scrollView.contentView
        let target =
            document.isFlipped ? CGFloat(y) : document.frame.height - clip.bounds.height - y
        scrollClip(to: target)
        // The document can take its new height on the layout after this one, and the clip
        // view keeps within it: once more on the main queue's next turn, unless something
        // moved it in between (the user's scrolling is theirs).
        let placed = clip.bounds.origin.y
        guard abs(placed - target) > ScrollSample.epsilon / 2 else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, self.scrollView?.contentView.bounds.origin.y == placed else { return }
            self.scrollClip(to: target)
        }
    }

    private func scrollClip(to y: CGFloat) {
        guard let scrollView else { return }
        let clip = scrollView.contentView
        clip.scroll(to: NSPoint(x: clip.bounds.origin.x, y: y))
        scrollView.reflectScrolledClipView(clip)
    }

    /// The lazy stack can lay out nothing for the view after the scroll view moved it by
    /// itself within a layout (the content came out shorter than estimated and the offset
    /// was put back in range): a blank view, until something scrolls. With rows to show and
    /// none laid out, the scroll view is moved a point and back, on the main queue's next
    /// turns, as the app's own placements: the stack then lays out the rows in view.
    func nudgeIfBlank(rowsExist: Bool) {
        guard rowsExist, shown.isEmpty, !nudging, scrollView != nil else { return }
        nudging = true
        DispatchQueue.main.async { [weak self] in
            guard let self, self.shown.isEmpty, let scrollView = self.scrollView else {
                self?.nudging = false
                return
            }
            let clip = scrollView.contentView
            let y = clip.bounds.origin.y
            let inset = (self.liveOffset ?? 0) - (self.sample?.offset ?? self.liveOffset ?? 0)
            let by: CGFloat = y >= 1 ? -1 : 1
            self.note("blank: no row laid out; the scroll view nudged at \(y)")
            self.placing(Double(y + by) - inset)
            self.placing(Double(y) - inset)
            self.scrollClip(to: y + by)
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.scrollClip(to: y)
                self.nudging = false
                // Still blank a few frames on: the view places itself by a row.
                DispatchQueue.main.asyncAfter(deadline: .now() + ScrollTracker.blankWait) {
                    [weak self] in
                    guard let self, self.shown.isEmpty, self.hiddenAt == nil,
                        self.placedByRow < ScrollTracker.maxPlacedByRow
                    else { return }
                    self.placedByRow += 1
                    self.stillBlank?()
                }
            }
        }
    }

    /// The top visible block now: the row over the view's top edge, else the first below
    /// it; with its top in the column (`keepRead`).
    func noteRead() {
        guard let live = liveOffset else { return }
        let inset = live - (sample?.offset ?? live)
        var views: [Int: Double] = [:]
        for id in shown where placed(id) {
            if let top = tops[id] {
                views[id] = ScrollTracker.view(top: top, live: live, inset: inset)
            }
        }
        let over = views.filter { $0.value <= 0 }.max { ($0.value, -$0.key) < ($1.value, -$1.key) }
        guard let id = over?.key ?? ScrollTracker.anchor(views), let top = tops[id] else {
            read = nil
            return
        }
        read = ReadRow(id: id, top: top, live: live)
    }

    /// The top visible block moved in the view while nothing else holds the view: blocks
    /// above it changed height (the stack measured rows it had estimated, as they first come
    /// near the view) and the scroll view did not move the view with it. The view moves
    /// with it, as the app's own placement, so what is read stays where it is (ui-spec 7.6)
    /// and the user's scrolling stands. Not while the view follows (the end is held) or a
    /// page, a trim or a hidden screen is held.
    private func keepRead(_ id: Int, top: CGFloat) {
        guard keepsRead, rebase == nil, hiddenAt == nil, let read, read.id == id,
            let live = liveOffset
        else { return }
        // How far the row moved in the view: the scroll view may have moved the view with
        // it already, and then nothing is left to do.
        let delta = Double(top - read.top) - (live - read.live)
        self.read = ReadRow(id: id, top: top, live: live)
        guard abs(delta) > ScrollSample.epsilon else { return }
        let inset = live - (sample?.offset ?? live)
        note(
            "kept read: row \(id) moved \(delta) in the view; the view's top \(live) → \(live + delta)"
        )
        placing(live + delta - inset)
        place(at: live + delta)
    }

    /// The user's hand went onto the scroll view or off it; true when it was let go.
    func hand(_ user: Bool) -> Bool {
        guard user != userScrolling else { return false }
        userScrolling = user
        if user { placements = [] }
        return !user
    }
}

/// Reports a row's top in the column to the tracker and the probe. The value changes only
/// when something above the row changes height, never as the view scrolls, so it costs
/// nothing a scroll frame. A row laid out again where it was reports no new top: its last
/// one stands.
struct RowTop: ViewModifier {
    let id: Int
    let model: TranscriptModel
    @Environment(\.transcriptAnchor) private var anchor
    @Environment(\.transcriptProbe) private var probe

    func body(content: Content) -> some View {
        if anchor != nil || probe != nil {
            content
                .onGeometryChange(for: RowPlace.self) { geometry in
                    // Its top in the column, and the layout it was placed in: the view's top
                    // in the content as this row saw it. Every row placed reports as the view
                    // scrolls.
                    let top = geometry.frame(in: .named(TranscriptColumn.space)).minY
                    let inView = geometry.frame(in: .scrollView).minY
                    return RowPlace(
                        top: top, layout: RowLayout(offset: TranscriptColumn.edge + top - inView),
                        height: geometry.size.height)
                } action: { place in
                    anchor?.heights[id] = place.height
                    anchor?.rowMoved(id, top: place.top, in: place.layout)
                    probe?.top(id, place.top, layout: place.layout, in: ObjectIdentifier(model))
                }
                .onAppear {
                    anchor?.rowShown(id)
                    probe?.topShown(id, in: ObjectIdentifier(model))
                }
                .onDisappear {
                    anchor?.rowLeft(id)
                    probe?.topGone(id, in: ObjectIdentifier(model))
                }
        } else {
            content
        }
    }
}

/// The top sentinel (ui-spec 5.19, "Earlier history"): while earlier cells exist, the
/// column starts with three skeleton blocks, the word "Loading" in low-memory mode. The
/// reader meets it only after outrunning the pages fetched ahead; laid out, it fetches.
struct TopSentinel: View {
    let model: TranscriptModel
    @Environment(\.look) private var look
    @Environment(\.transcriptAnchor) private var anchor

    var body: some View {
        VStack(alignment: .leading, spacing: look.size.blockGap) {
            ForEach(0..<(look.lowMemory ? 1 : 3), id: \.self) { _ in
                Skeleton(delayed: false)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onAppear {
            anchor?.sentinelShown = true
            model.topReached()
        }
        .onDisappear { anchor?.sentinelShown = false }
    }
}

private struct TranscriptAnchorKey: EnvironmentKey {
    static let defaultValue: ScrollTracker? = nil
}

extension EnvironmentValues {
    /// The tracker the transcript's rows report their tops to; nil outside its scroll view.
    var transcriptAnchor: ScrollTracker? {
        get { self[TranscriptAnchorKey.self] }
        set { self[TranscriptAnchorKey.self] = newValue }
    }
}

/// Finds the AppKit scroll view the transcript is drawn in, on every system: once on
/// entering a window, and again if it moves. Where SwiftUI does not report the scroll
/// phase (macOS 14), `live` hears the scroll view's own live-scroll notifications: a drag,
/// a gesture and its momentum are the user's.
struct ScrollViewProbe: NSViewRepresentable {
    let found: @MainActor (NSScrollView?) -> Void
    var live: (@MainActor (Bool) -> Void)? = nil

    func makeNSView(context: Context) -> Probe {
        let view = Probe()
        view.found = found
        view.live = live
        return view
    }

    func updateNSView(_ view: Probe, context: Context) {
        view.found = found
        view.live = live
    }

    final class Probe: NSView {
        var found: (@MainActor (NSScrollView?) -> Void)?
        var live: (@MainActor (Bool) -> Void)?
        private var observers: [NSObjectProtocol] = []

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let scrollView = window == nil ? nil : enclosingScrollView
            observe(scrollView)
            found?(scrollView)
        }

        private func observe(_ scrollView: NSScrollView?) {
            for observer in observers { NotificationCenter.default.removeObserver(observer) }
            observers = []
            guard let scrollView, live != nil else { return }
            let names: [(Notification.Name, Bool)] = [
                (NSScrollView.willStartLiveScrollNotification, true),
                (NSScrollView.didEndLiveScrollNotification, false),
            ]
            for (name, user) in names {
                observers.append(
                    NotificationCenter.default.addObserver(
                        forName: name, object: scrollView, queue: .main
                    ) { [weak self] _ in
                        MainActor.assumeIsolated { self?.live?(user) }
                    })
            }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}
