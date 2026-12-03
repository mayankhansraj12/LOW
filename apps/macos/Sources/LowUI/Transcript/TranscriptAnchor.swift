import AppKit
import LowModels
import SwiftUI

// Keeping the place read across a page (ui-spec 7.6, 5.19 "Earlier history"; plan 3.3).
//
// Earlier cells are fetched by the model and staged; the mounted view commits them. Before
// it does, the tracker remembers the rows laid out with their tops in the column and the
// scroll view's offset. When one of those rows reports its new top, the difference is the
// height that arrived above it: if the scroll view already moved by that much (SwiftUI kept
// the place itself, as the bottom anchor does at the end), nothing moves; otherwise the view
// is placed that much further down from where it is now, which keeps the user's own
// scrolling of that frame. It is measured, so it is idempotent, and it acts only around the
// app's own insertions. A trim and the top sentinel leaving are the same with a negative
// height.

/// A page or a trim going in above what is read.
struct Rebase: Equatable {
    /// The rows laid out when it began, by id, with their tops in the column.
    let tops: [Int: CGFloat]
    /// The column's height when it began.
    let height: CGFloat?
    /// The view's top in the content when it began, as the scroll view had it.
    let offset: Double
    /// The scroll view's offset less the samples' (a constant inset, 0 in a plain window):
    /// a move is worked out in the scroll view's terms and recognised in the samples'.
    let inset: Double
    /// Tells a stale fallback from this rebase's.
    let serial: Int
    /// How far the tracker itself moved the view since it began.
    var applied = 0.0
    /// Where the tracker last put the view's top, in the samples' terms, until a sample
    /// finds it there.
    var landing: Double?
    /// A row it remembered reported its new top, and the move that called for was made.
    var settled = false
    /// Every row it remembered left the layout without reporting: the column's growth
    /// stands in for theirs until one is laid out again.
    var lost = false
}

extension ScrollTracker {
    /// A rebase that no remembered row answers ends after this long (nothing was laid out).
    static let rebaseTimeout: Duration = .milliseconds(120)

    /// The move that keeps the place read once a remembered row reports `delta`, the
    /// height that arrived above it (negative for what left): nil when nothing more is to
    /// move.
    ///
    /// - Parameters:
    ///   - moved: how far the view's top moved since the rebase began, by anyone: the
    ///     scroll view keeping the end pinned, the user's hand, the tracker.
    ///   - applied: how much of that the tracker moved itself.
    ///
    /// Before the tracker moved anything, a view that already moved by `delta` (within a
    /// point, or 1 % of a large `delta`) was kept in place by the scroll view, and the
    /// user's scrolling of that frame is too small to be mistaken for it: a page is
    /// thousands of points. Otherwise the rest of `delta` is added to where the view is,
    /// which keeps whatever the user scrolled meanwhile.
    static func correction(delta: Double, moved: Double, applied: Double) -> Double? {
        if applied == 0, abs(moved - delta) <= max(1, abs(delta) / 100) { return nil }
        let rest = delta - applied
        return abs(rest) < ScrollSample.epsilon ? nil : rest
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

    /// A page or trim is about to go in: remember the rows laid out, the column's height and
    /// the live offset; after `rebaseTimeout` it ends whatever happened.
    func beginRebase() {
        rebaseSerial &+= 1
        let live = liveOffset ?? 0
        rebase = Rebase(
            tops: tops, height: content?.height, offset: live,
            inset: live - (sample?.offset ?? live), serial: rebaseSerial)
        // Placements worked out before it are in the old content's terms.
        placements = []
        probe?.rebaseBegan(rows: tops.count, offset: live)
        let serial = rebaseSerial
        let wait = rebaseWait
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: wait)
            guard let self, self.rebase?.serial == serial else { return }
            self.probe?.rebaseNote("no remembered row reported in time")
            self.finishRebase()
        }
    }

    /// Nothing went in or out after all.
    func cancelRebase() {
        rebase = nil
    }

    /// A row reported its top in the column. While a rebase runs, the first remembered row
    /// to report tells how much arrived above it.
    func rowMoved(_ id: Int, top: CGFloat) {
        tops[id] = top
        guard var rebase, !rebase.settled, let old = rebase.tops[id] else { return }
        let delta = Double(top - old)
        rebase.settled = true
        guard let live = liveOffset,
            let move = ScrollTracker.correction(
                delta: delta, moved: live - rebase.offset, applied: rebase.applied)
        else {
            probe?.rebaseNote("row \(id) moved \(delta): kept")
            self.rebase = rebase
            if rebase.landing == nil { finishRebase() }
            return
        }
        probe?.rebaseNote("row \(id) moved \(delta): placed \(move) further")
        rebase.applied += move
        rebase.landing = live + move - rebase.inset
        self.rebase = rebase
        placing(live + move - rebase.inset)
        place(at: live + move)
    }

    /// A row left the layout. When every remembered row has left without reporting (the
    /// scroll view kept its offset, so they went below the view), the column's growth is
    /// the height that arrived, as the stack estimated it.
    func rowLeft(_ id: Int) {
        tops[id] = nil
        guard var rebase, !rebase.settled, !rebase.lost, !rebase.tops.isEmpty,
            rebase.tops.keys.allSatisfy({ tops[$0] == nil })
        else { return }
        rebase.lost = true
        self.rebase = rebase
        probe?.rebaseNote("every remembered row left")
        followColumn()
    }

    /// The remembered rows are gone: the view moves with the column's growth, and the
    /// first of them laid out again tells the rest.
    private func followColumn() {
        guard var rebase, rebase.lost, !rebase.settled, rebase.applied == 0,
            let then = rebase.height, let now = content?.height, let live = liveOffset
        else { return }
        let delta = Double(now - then)
        guard abs(delta) > ScrollSample.epsilon,
            let move = ScrollTracker.correction(
                delta: delta, moved: live - rebase.offset, applied: 0)
        else { return }
        probe?.rebaseNote("the column grew \(delta): placed \(move) further")
        rebase.applied = move
        rebase.landing = live + move - rebase.inset
        self.rebase = rebase
        placing(live + move - rebase.inset)
        place(at: live + move)
    }

    /// A sample while a rebase runs: it is stored and nothing else happens, unless it
    /// shows the view where the tracker put it and the rebase is done; then true, and the
    /// sample goes to the model as rebased.
    func rebaseSampled(_ sample: ScrollSample) -> Bool {
        followColumn()
        guard var rebase else { return false }
        if let landing = rebase.landing,
            abs(sample.offset - landing) <= ScrollTracker.placeSlack
        {
            rebase.landing = nil
            self.rebase = rebase
        }
        guard rebase.settled, rebase.landing == nil else { return false }
        endRebase()
        return true
    }

    /// The rebase is over: the next sample replaces the follow machine's geometry.
    func endRebase() {
        rebase = nil
        rebasedNext = true
    }

    /// `endRebase` outside a sample: the view is measured once more on the main queue's
    /// next turn, after the layout under way, so the rebased sample is the new one.
    private func finishRebase() {
        endRebase()
        let ended = rebaseEnded
        DispatchQueue.main.async { ended?() }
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
/// nothing a scroll frame.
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
