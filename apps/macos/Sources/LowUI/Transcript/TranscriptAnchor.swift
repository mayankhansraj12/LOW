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
// first look waits for the page's layout to be over. Where a remembered row is laid out
// and its move agrees with the column's growth to within a view, the view moves by it.
// Otherwise the stack has placed them where nothing measured says (rows above and below
// the view estimated anew), and only the row itself can tell: the row read first is
// scrolled to, once, and when it reports, put where it was in the view, less what the user
// scrolled meanwhile. After the first look the view only follows the rows' later reports,
// so the user's wheel is never fought; a remembered row that leaves later says nothing.
// The hold ends once the layout has been still for `rebaseQuiet`, at most `rebaseLongest`
// or `rebaseMostMoves` moves. Where SwiftUI kept the place itself, nothing moves. A view
// that follows the end holds the end instead. A trim and the top sentinel leaving are the
// same.
//
// A kept screen hidden (another session shown) cannot be scrolled; whatever lays it out
// meanwhile, it is shown again where it was: the place is remembered when it is hidden,
// the rows read are held there while hidden, and the first look after it is shown puts
// them back where they were (scrolling to the row read first if none is laid out).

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

/// A row scrolled to by the first look, and where it goes in the view once it reports.
struct RowReveal: Equatable {
    let row: Int
    let at: Double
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
    /// The row read first was scrolled to, and goes this far below the view's top edge
    /// once it reports.
    var reveal: RowReveal?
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
    /// `row` is how far the remembered row laid out moved, nil with none laid out; `grew`
    /// how much the column grew, nil unknown. Where they disagree by more than `view`, or
    /// no row is laid out, the column's growth is taken: in the page's own layout the rows
    /// near the view can stay near where they were while the column takes the whole page.
    static func firstShift(row: Double?, grew: Double?, view: Double) -> Double? {
        if let grew, abs(grew) > ScrollSample.epsilon,
            row.map({ abs($0 - grew) > max(view, 1) }) ?? true
        {
            return grew
        }
        return row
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
        for id in shown {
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
        note("hidden: " + words(place))
    }

    /// The screen is shown again: the rows read go back where they were when it was hidden
    /// (or, `following`, the view onto the end), and are held there while it settles.
    func screenShown(following: Bool) {
        guard let place = hiddenAt else { return }
        hiddenAt = nil
        begin(.back, following: following, from: place)
        if !following { holdLater() }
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
    }

    /// A row reported its top in the column. While a rebase holds the rows, the view moves
    /// with it; the first time, once the page's own layout is over.
    func rowMoved(_ id: Int, top: CGFloat) {
        tops[id] = top
        shown.insert(id)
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
        guard let rebase, !rebase.end, rebase.place.tops[id] != nil,
            rebase.kind == .back || rebase.reveal != nil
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

    /// The row `place` is held by now: its anchor while laid out, else the row it remembers
    /// laid out nearest it; nil with none laid out.
    func heldRow(_ place: Place) -> Int? {
        let laidOut = place.tops.keys.filter { shown.contains($0) && tops[$0] != nil }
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
        if let reveal = rebase.reveal {
            // Scrolled to: the row read goes where it belongs, once it is laid out.
            guard shown.contains(reveal.row), let top = tops[reveal.row],
                let then = place.tops[reveal.row]
            else {
                self.rebase = rebase
                return false
            }
            rebase.reveal = nil
            rebase.shift = Double(top - then)
            let target = ScrollTracker.offset(top: top, at: reveal.at, inset: place.inset)
            return move(&rebase, to: target, from: live, "row \(reveal.row), scrolled to")
        }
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
            return revealAnchor(&rebase, userMoved: 0, "shown again with none laid out")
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
        let view = viewport.map(Double.init) ?? 0
        note(
            "rebase: first look: row \(row.map(String.init) ?? "none") moved "
                + "\(moved.map { "\($0)" } ?? "-"), the column grew "
                + "\(grew.map { "\($0)" } ?? "-")")
        guard let shift = ScrollTracker.firstShift(row: moved, grew: grew, view: view) else {
            self.rebase = rebase
            return false
        }
        if let moved, shift == moved {
            rebase.shift = shift
            if ScrollTracker.kept(shift, moved: live - place.offset) {
                note("rebase: the scroll view kept the place")
                self.rebase = rebase
                return false
            }
            return move(&rebase, to: live + shift, from: live, "the first look")
        }
        // The rows read are not where any measure says: the row read first tells.
        return revealAnchor(&rebase, userMoved: live - place.offset, "the rows read lost")
    }

    /// Scrolls to the row read first, once; when it reports, it goes where it was in the
    /// view less `userMoved`, what the user scrolled since the place was taken.
    private func revealAnchor(_ rebase: inout Rebase, userMoved: Double, _ why: String) -> Bool {
        guard let anchor = rebase.place.anchor, let at = rebase.place.views[anchor] else {
            self.rebase = rebase
            return false
        }
        rebase.reveal = RowReveal(row: anchor, at: at - userMoved)
        rebase.moves += 1
        self.rebase = rebase
        note("rebase: \(why): row \(anchor) scrolled to, to go \(at - userMoved) into the view")
        let reveal = self.reveal
        DispatchQueue.main.async { reveal?(anchor, .top) }
        restartQuiet()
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
        probe?.rebaseNote(text)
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
                .onGeometryChange(for: CGFloat.self) { geometry in
                    geometry.frame(in: .named(TranscriptColumn.space)).minY
                } action: { top in
                    anchor?.rowMoved(id, top: top)
                    probe?.top(id, top, in: ObjectIdentifier(model))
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
