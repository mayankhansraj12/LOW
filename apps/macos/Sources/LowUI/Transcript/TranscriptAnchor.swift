import AppKit
import LowModels
import SwiftUI

// Keeping the place read across a page (ui-spec 7.6, 5.19 "Earlier history"; plan 3.3).
//
// Earlier cells are fetched by the model and staged; the mounted view commits them. Before
// it does, the tracker remembers where each row laid out was in the view. Then it holds
// them there: whenever one of those rows reports its top in the column, the view is placed
// so that the row is where it was, and a remembered row the layout lost is brought back
// into view so it can report. The lazy stack places the rows of a page more than once: in
// the page's own layout the rows near the view stay close to where they were while the
// column takes the page's whole height, and the layout after it puts every row where the
// stack's estimates say. So the first look waits for the page's layout to be over, and
// where a row's move and the column's growth disagree by more than a view, the column's
// is taken; the rows' reports refine it. The hold lasts until the layout has been still for
// `rebaseQuiet`, at most `rebaseLongest`. It is measured, so it is idempotent: where
// SwiftUI kept the place itself, nothing moves. A view that follows the end holds the end
// instead. A trim and the top sentinel leaving are the same.

/// A page or a trim going in above what is read.
struct Rebase: Equatable {
    /// The view followed the end when it began: the end is held, not a row.
    let end: Bool
    /// The rows laid out when it began, by id, with where each one's top was in the view:
    /// 0 at the view's top edge, growing downwards.
    let views: [Int: Double]
    /// The row the place is held by: the first whose top was at or below the view's top
    /// edge (else the one nearest above it), as a reader reads.
    let anchor: Int?
    /// The scroll view's offset less the samples' (a constant inset, 0 in a plain window):
    /// a move is worked out in the scroll view's terms and recognised in the samples'.
    let inset: Double
    /// The view's top in the content when it began, as the scroll view had it.
    let offset: Double
    /// The column's height when it began.
    let height: CGFloat?
    /// Tells a stale timer from this rebase's.
    let serial: Int
    /// The first look, once the page's own layout is over, is still to come.
    var first = true
    /// How far the user scrolled while it ran, with a hand on the scroll view: kept.
    var userShift = 0.0
    /// Where the scroll view had the view's top when the tracker last looked or moved it;
    /// nil after a row was brought into view, until the next look.
    var expected: Double?
    /// The tracker's moves so far.
    var moves = 0
    /// A remembered row is being brought into view.
    var revealing = false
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

    /// A page or trim is about to go in: remember where the rows laid out are in the view
    /// (or, `following`, that the end is held).
    func beginRebase(following: Bool) {
        rebaseSerial &+= 1
        let live = liveOffset ?? 0
        let inset = live - (sample?.offset ?? live)
        var views: [Int: Double] = [:]
        if !following {
            for id in shown {
                if let top = tops[id] {
                    views[id] = ScrollTracker.view(top: top, live: live, inset: inset)
                }
            }
        }
        let anchor = ScrollTracker.anchor(views)
        rebase = Rebase(
            end: following, views: views, anchor: anchor, inset: inset, offset: live,
            height: content?.height, serial: rebaseSerial, expected: live)
        // Placements worked out before it are in the old content's terms.
        placements = []
        probe?.rebaseBegan()
        if following {
            note("rebase: holding the end; the view's top at \(live)")
        } else if let anchor, let at = views[anchor] {
            note(
                "rebase: holding row \(anchor) at \(at) in the view (\(views.count) rows laid "
                    + "out); the view's top at \(live)")
        } else {
            note("rebase: no row laid out to hold; the view's top at \(live)")
        }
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

    /// Nothing went in or out after all, or a jump takes the view: no more holding.
    func cancelRebase() {
        rebase = nil
    }

    /// A row reported its top in the column. While a rebase holds the rows, the view moves
    /// to keep it where it was; the first time, once the page's own layout is over.
    func rowMoved(_ id: Int, top: CGFloat) {
        tops[id] = top
        shown.insert(id)
        guard let rebase, !rebase.end, rebase.views[id] != nil else { return }
        if rebase.first {
            holdLater()
        } else {
            hold()
        }
    }

    /// A row was laid out. A remembered one may come back where it was, which no new top
    /// reports: it is looked at once this layout is over.
    func rowShown(_ id: Int) {
        shown.insert(id)
        guard let rebase, !rebase.end, rebase.views[id] != nil else { return }
        holdLater()
    }

    /// A row left the layout; its last top is kept, for when it comes back unmoved. A
    /// remembered row leaving may leave none of them laid out: looked at once this layout
    /// is over.
    func rowLeft(_ id: Int) {
        shown.remove(id)
        guard let rebase, !rebase.end, rebase.views[id] != nil else { return }
        holdLater()
    }

    private func holdLater() {
        let serial = rebaseSerial
        DispatchQueue.main.async { [weak self] in
            guard let self, self.rebase?.serial == serial else { return }
            self.hold()
        }
    }

    /// Puts the view where the remembered rows are where they were: by the anchor while it
    /// is laid out, else by the remembered row laid out nearest it; with none laid out, the
    /// anchor is brought into view so it reports. The first look takes the column's growth
    /// where a row's move disagrees with it by more than a view. True when it moved the
    /// view or asked for a row.
    @discardableResult func hold() -> Bool {
        guard var rebase, !rebase.end, let anchor = rebase.anchor,
            let anchorAt = rebase.views[anchor], let live = liveOffset
        else { return false }
        guard rebase.moves < ScrollTracker.rebaseMostMoves else {
            note("rebase: \(rebase.moves) moves and still moving: ends")
            finishRebase()
            return false
        }
        // The user's own scrolling since the last look stays theirs.
        if userScrolling, let expected = rebase.expected { rebase.userShift += live - expected }
        rebase.expected = live
        let laidOut = rebase.views.keys.filter { shown.contains($0) && tops[$0] != nil }
        let row =
            laidOut.contains(anchor)
            ? anchor
            : laidOut.min { a, b in
                (abs(rebase.views[a]! - anchorAt), a) < (abs(rebase.views[b]! - anchorAt), b)
            }
        let rowTarget = row.flatMap { row in
            tops[row].map {
                ScrollTracker.offset(top: $0, at: rebase.views[row]!, inset: rebase.inset)
            }
        }
        if rebase.first {
            rebase.first = false
            var grew: Double?
            if let then = rebase.height, let now = content?.height { grew = Double(now - then) }
            let moved = rowTarget.map { $0 - rebase.offset }
            let view = viewport.map(Double.init) ?? 0
            note(
                "rebase: first look: row \(row.map(String.init) ?? "none") moved "
                    + "\(moved.map { "\($0)" } ?? "-"), the column grew \(grew.map { "\($0)" } ?? "-")"
            )
            if let grew, abs(grew) > ScrollSample.epsilon,
                moved.map({ abs($0 - grew) > max(view, 1) }) ?? true
            {
                return move(
                    &rebase, to: rebase.offset + grew + rebase.userShift, from: live, "the column")
            }
        }
        guard let row, let rowTarget else {
            self.rebase = rebase
            guard !rebase.revealing else { return false }
            self.rebase?.revealing = true
            self.rebase?.expected = nil
            note("rebase: no remembered row laid out; row \(anchor) brought into view")
            let reveal = self.reveal
            DispatchQueue.main.async { reveal?(anchor, .top) }
            restartQuiet()
            return true
        }
        rebase.revealing = false
        return move(&rebase, to: rowTarget + rebase.userShift, from: live, "row \(row)")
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
        rebase.expected = target
        self.rebase = rebase
        note("rebase: by \(by), the view's top \(live) → \(target)")
        placing(target - rebase.inset)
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
        if !placeAtEnd() {
            if let placer {
                placer(max(0, sample.contentHeight - sample.viewHeight))
            } else {
                let reveal = self.reveal
                DispatchQueue.main.async { reveal?(TranscriptScroll.endID, .bottom) }
            }
        }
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
