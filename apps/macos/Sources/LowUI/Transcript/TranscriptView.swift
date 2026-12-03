import LowModels
import LowProtocol
import SwiftUI

/// The transcript (ui-spec 6.1.3): the session's cells as blocks, oldest first, in a
/// column 760 wide with 16 above its first block and 16 below its last. A lazy stack lays
/// out only the rows near the view; the view starts at the end and follows it (7.6).
/// Skeletons stand in while the session attaches; a session with no messages shows the
/// new-session block. A guest (a sub-agent's conversation in the sub-agent sheet, 6.18) is
/// the list "Sub-agent conversation" and never shows the new-session block.
public struct TranscriptView: View {
    let model: TranscriptModel
    /// The cards that wait (5.21): the one on show is the last block.
    let approvals: ApprovalsModel?
    @Environment(\.look) private var look

    public init(model: TranscriptModel, approvals: ApprovalsModel? = nil) {
        self.model = model
        self.approvals = approvals
    }

    public var body: some View {
        Group {
            if !model.isLoaded {
                TranscriptSkeleton()
            } else if model.showsNewSession && approvals?.current == nil {
                NewSessionView(model: model)
            } else {
                TranscriptScroll(model: model, approvals: approvals)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(look.color(.background))
        .environment(
            \.openURL,
            OpenURLAction { url in
                model.open(url)
                return .handled
            }
        )
        .onAppear { model.streamFps = look.streamFps }
        .onChange(of: look.streamFps) { _, fps in model.streamFps = fps }
        // A file reference's text (plan-attachments 7.8).
        .lowPopover(
            isPresented: Binding(
                get: { model.filePeek != nil }, set: { if !$0 { model.closePeek() } }),
            arrowEdge: .top
        ) {
            if let peek = model.filePeek { FilePeekView(model: model, peek: peek) }
        }
        .accessibility(TranscriptView.list(model), grouping: .contain)
        // A fetched page's messages are cut into segments off the main thread, in this look.
        .onAppear { model.prepare = DrawnMarkdown.prepare(look) }
        .onChange(of: look) { _, look in model.prepare = DrawnMarkdown.prepare(look) }
        // Another session is another scroll view, which starts at its end.
        .id(ObjectIdentifier(model))
    }

    /// The list's role and name (8.3): "Conversation", or in the sub-agent sheet "Sub-agent
    /// conversation".
    @MainActor static func list(_ model: TranscriptModel) -> A11yDescriptor {
        model.isGuest
            ? A11yDescriptor(.list, A11y.subAgentConversation) : TranscriptA11y.conversation
    }

    /// The sub-agent a row's line opens in the sub-agent sheet (6.18): the one sub-agent of
    /// a "Sub-agent · {task}" step, or a `task` row of its own, once the host has its node.
    /// `nil` for anything else, and in a guest.
    @MainActor static func agentCall(_ model: TranscriptModel, _ row: TranscriptRow) -> String? {
        guard !model.isGuest else { return nil }
        switch row {
        case .step(let step):
            guard step.task, step.agents <= 1 else { return nil }
            return step.cells.lazy.compactMap { model.agent(at: $0) }.first?.call
        case .cell(let index):
            return model.agent(at: index)?.call
        case .group:
            return nil
        }
    }

    /// Enter or Space on the focused block: a sub-agent's line opens its transcript;
    /// anything else does what the model's `activateFocus` does. Whether there was
    /// something to do.
    @MainActor static func activate(_ model: TranscriptModel) -> Bool {
        if let focus = model.focus, focus.code == nil,
            let row = model.rows.first(where: { $0.id == focus.row }),
            let call = agentCall(model, row)
        {
            model.openAgent(call)
            return true
        }
        return model.activateFocus()
    }
}

/// The content's frame and the viewport's height, for the samples the follow machine reads
/// (`ScrollSample`), and the glides under way. Not observed: samples never redraw anything.
@MainActor final class ScrollTracker {
    var content: CGRect?
    var viewport: CGFloat?
    /// Scrolls to the end made since the view was last at its end. A lazy stack learns the
    /// height of rows below as it lays them out, so one scroll may stop short; each sample
    /// that finds the view short while it follows scrolls again: by a scroll to a row, at
    /// most `maxPasses` times.
    var passes = 0
    /// A jump's glide or fade-through runs: samples feed the model but move nothing.
    var jumping = false
    /// The content's height the follow glide in flight heads for; nil when none flies.
    var followTarget: Double?
    /// Follow glides started since the view was last at its end: a glide that keeps
    /// landing short (rows below re-estimated) gives way to the passes.
    var followGlides = 0
    /// Counts jumps, so a fallback finds out whether its jump is still the one running.
    var jumpSerial = 0
    /// Where the app asked the view's top to go, oldest first: a pass to the end, a glide's
    /// start and its end, each worked out from the sample of its time. The sample that finds
    /// the view at one of them shows the app's move, not the user's scroll: the lazy stack
    /// can re-estimate its rows before the move lands, and then the view seems to have gone
    /// up and away from the end. The user's hand on the scroll view clears them.
    var placements: [Double] = []
    /// `TranscriptModel.arrivals` when the view appeared: until content arrives, the
    /// content grows only as the stack lays out rows it had estimated, and the view keeps
    /// to the end at once rather than gliding (a session just shown starts still, at its
    /// end).
    var arrivalsAtStart: Int?
    /// The user's hand is on the scroll view (a drag, a wheel, its momentum or bounce): the
    /// view is theirs, even past an edge.
    var userScrolling = false
    /// The viewport's height at the last sample: after a resize the scroll view puts its
    /// offset back in range itself.
    var sampledViewport: Double?
    /// The AppKit scroll view SwiftUI draws the transcript in, found on every system: macOS
    /// 14's way places the view at the end through it, and a page's rebase places it
    /// through it on both ways.
    weak var scrollView: NSScrollView?
    /// The last top each row reported, by row id, in the column (`TranscriptColumn.space`):
    /// it changes when something above a row changes height, never as the view scrolls.
    var tops: [Int: CGFloat] = [:]
    /// The last height each row reported, by row id.
    var heights: [Int: CGFloat] = [:]
    /// The layout each row's last report was made in (`RowLayout`), and the latest one any
    /// row reported in: a row's top is trusted only when it was reported in the latest.
    var seen: [Int: RowLayout] = [:]
    var latest: RowLayout?
    /// The rows laid out now.
    var shown: Set<Int> = []
    /// A page or trim is going in (`TranscriptAnchor.swift`): the place read is held, and
    /// samples reach the follow machine only as `rebased`, until it is over.
    var rebase: Rebase?
    /// The sample after a rebase goes to the model as `rebased`.
    var rebasedNext = false
    /// A page or trim waits for the view to commit it, after the glide in flight lands.
    var stageWaits = false
    /// Counts rebases, so a fallback finds out whether its rebase is still the one running.
    var rebaseSerial = 0
    /// How long the layout must be still before a rebase ends, and how long one may last:
    /// `rebaseQuietTime` and `rebaseLongestTime`, other in a test that needs them to be.
    var rebaseQuiet = ScrollTracker.rebaseQuietTime
    var rebaseLongest = ScrollTracker.rebaseLongestTime
    /// Counts the rebase's still periods, so a timer finds out whether it is the last one.
    var quietSerial = 0
    /// Where the view was when its screen was hidden (a kept session left), until it is
    /// shown again.
    var hiddenAt: Place?
    /// The top visible block, kept where it is while the view does not follow (`keepRead`).
    var read: ReadRow?
    /// The view does not follow and nothing else holds it: what is read is kept in place.
    var keepsRead = false
    /// The last sample a hold of the end took: an upward scroll after it is the user's.
    var heldSample: ScrollSample?
    /// Where the hidden screen's view was last held, for the screen shown again.
    var hiddenSync: HiddenSync?
    /// A nudge of a blank view is on its way (`nudgeIfBlank`).
    var nudging = false
    /// Runs when a nudge left the view blank (`nudgeIfBlank`): the view places itself by a
    /// row.
    var stillBlank: (@MainActor () -> Void)?
    /// Times the view was placed by a row since rows were last laid out in it.
    var placedByRow = 0
    /// The most times it is, before rows are laid out again.
    static let maxPlacedByRow = 2
    /// How many times a landed jump is looked at again (`afterLanding`), and how soon.
    static let landingLooks = 4
    static let landingWait = 0.1
    /// How long a nudged view may stay blank before it is placed by a row: a few frames.
    static let blankWait = 0.05
    /// The view is being placed by a row: its samples are not scrolls (`settleByRow`).
    var settlingByRow = false
    var byRowSerial = 0
    /// How long a placing by a row settles.
    static let byRowSettle = Duration.milliseconds(250)
    /// Whether the transcript has rows to lay out.
    var rowsExist: (@MainActor () -> Bool)?
    /// The height a cell of a page put in has taken, as the column grew by it: how many
    /// cells a piece of the next page may hold (`pieceLimit`).
    var cellHeight: Double?
    /// The top sentinel is laid out: while it stays, each page is followed by another.
    var sentinelShown = false
    /// Puts the view's top at an offset where no scroll view was found: macOS 15's
    /// `ScrollPosition`.
    var placer: (@MainActor (_ y: Double) -> Void)?
    /// Measures the view again once a rebase that ended outside a sample is over.
    var rebaseEnded: (@MainActor () -> Void)?
    /// The tests' probe, told what each rebase did, and the transcript's name in its notes.
    weak var probe: TranscriptProbe?
    var tag = ""

    static let maxPasses = 3
    /// The placements kept: older ones were overtaken.
    static let maxPlacements = 4
    /// A placement lands on whole points (pixels on a 1x display), so this near counts.
    static let placeSlack = 1.0

    /// The app is putting the view's top at `y`.
    func placing(_ y: Double) {
        placements.append(y)
        if placements.count > ScrollTracker.maxPlacements { placements.removeFirst() }
    }

    /// Whether the app placed the view where `sample` has it, without using the placement
    /// up (`byApp` does).
    func placedHere(_ sample: ScrollSample) -> Bool {
        placements.contains { abs($0 - sample.offset) <= ScrollTracker.placeSlack }
    }

    /// Whether `sample` finds the view where the app put it; that placement and the ones
    /// before it are then done.
    func byApp(_ sample: ScrollSample) -> Bool {
        guard
            let i = placements.lastIndex(where: {
                abs($0 - sample.offset) <= ScrollTracker.placeSlack
            })
        else { return false }
        placements.removeFirst(i + 1)
        return true
    }

    /// Puts the view at the end of the content as the scroll view measures it now, at once;
    /// false when there is no scroll view to place. A scroll to a row goes by the lazy
    /// stack's estimate of where the row is, and the stack measures rows only as it lays
    /// them out (a window that does not draw lays out little beyond the view), so it can
    /// land short of the end; this goes by the measured height, and each pass after it
    /// takes the view the rest of the way as rows below are measured.
    ///
    /// The scroll view takes the content's new height on the layout after the sample that
    /// asked for this, so it is placed once more on the main queue's next turn, unless
    /// something moved it in between (the user's scrolling is theirs).
    func placeAtEnd() -> Bool {
        guard let placed = placeAtEndNow() else { return false }
        DispatchQueue.main.async { [weak self] in
            guard let self, self.scrollView?.contentView.bounds.origin.y == placed else { return }
            _ = self.placeAtEndNow()
        }
        return true
    }

    /// `placeAtEnd`, now: where the view's top is afterwards, in the scroll view.
    private func placeAtEndNow() -> CGFloat? {
        guard let scrollView, let document = scrollView.documentView else { return nil }
        let clip = scrollView.contentView
        let end = max(0, document.frame.height - clip.bounds.height)
        let y = document.isFlipped ? end : 0
        if abs(clip.bounds.origin.y - y) > ScrollSample.epsilon / 2 {
            clip.scroll(to: NSPoint(x: clip.bounds.origin.x, y: y))
            scrollView.reflectScrolledClipView(clip)
        }
        return clip.bounds.origin.y
    }

    /// How far the view's top is past the farthest it can scroll to, the content's end at
    /// the viewport's bottom; never past for content shorter than the viewport.
    static func pastEnd(_ sample: ScrollSample) -> Double {
        sample.offset - max(0, sample.contentHeight - sample.viewHeight)
    }

    /// The current sample, once both the content and the viewport were measured.
    var sample: ScrollSample? {
        guard let content, let viewport else { return nil }
        return ScrollSample(
            offset: Double(-content.minY), distanceFromEnd: Double(content.maxY - viewport),
            viewHeight: Double(viewport))
    }
}

/// How the transcript moves its view to the end without snapping (3.8, 1.7 #7, #8): by
/// `ScrollPosition`, whose scrolls run inside an animation, on macOS 15 and later.
struct Glider {
    /// Scrolls to the bottom edge inside `animation`; `done` runs when it is complete.
    let glide: @MainActor (_ animation: Animation, _ done: @escaping @MainActor () -> Void) -> Void
    /// Puts the view's top at `y` at once.
    let jump: @MainActor (_ y: Double) -> Void

    /// The farthest the follow glide starts from: a critically damped `smooth` spring from
    /// rest peaks at `distance × ω / e`, which must stay under `follow_max_speed` (3000 pt
    /// a second). Farther, the view first moves at once to this far from the end.
    static var followReach: Double {
        let spring = MotionSpring.smooth
        return Double(Tokens.Motion.followMaxSpeed) * spring.response * M_E / (2 * Double.pi)
    }

    /// How long a jump glides: `distance` at `follow_max_speed`, at least `base_ms` and at
    /// most `page_ms`.
    static func jumpSeconds(_ distance: Double) -> Double {
        min(MotionSpeed.page.seconds, max(MotionSpeed.base.seconds, distance / 3000))
    }

    /// Past the longest glide and a `smooth` spring's settling: a glide whose completion
    /// has not come by then (its window does not draw) is taken as landed.
    static var settleSeconds: Double { 1.2 }

    /// A jump farther than `jump_views` views fades through instead of scrolling.
    static func fadesThrough(distance: Double, view: Double) -> Bool {
        view > 0 && distance > Double(Tokens.Motion.jumpViews) * view
    }
}

/// The scrolling column and the "Jump to latest" pill over it. On macOS 15 and later the
/// end is the scroll view's bottom edge (`ScrollPosition`), which needs no row laid out, and
/// the view glides there; on macOS 14 it is the end of the content as the AppKit scroll
/// view under it measures it, placed again as rows below are measured, and the view moves
/// at once. On both, earlier pages go in keeping the place read (`TranscriptAnchor.swift`).
struct TranscriptScroll: View {
    let model: TranscriptModel
    var approvals: ApprovalsModel? = nil

    /// The id of the space under the last block: scrolling to it shows the end.
    static let endID = Int.min
    /// The id of the card that waits, the last block.
    static let cardID = Int.min + 1

    @Environment(\.transcriptScrollsByRow) private var byRow

    var body: some View {
        if #available(macOS 15, *), !byRow {
            EdgeScroll(model: model, approvals: approvals)
        } else {
            TranscriptScroller(
                model: model, approvals: approvals, position: BottomAnchored(), glider: nil,
                place: nil, placesByScrollView: true
            ) {
                proxy, jump in
                // Only where the scroll view could not be reached: by rows.
                if jump, let last = model.rows.last?.id {
                    // The space under the last block is laid out only once that block is,
                    // so it is scrolled to on the next turn; that scroll goes by where the
                    // stack estimated the space, which can leave the view short of the end
                    // or above where it was, so once more on the turn after, by its layout.
                    proxy.scrollTo(last, anchor: .bottom)
                    Task { @MainActor in
                        proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom)
                        Task { @MainActor in
                            proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom)
                        }
                    }
                } else {
                    proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom)
                }
            }
        }
    }

    /// macOS 14: the view starts at the end and keeps it pinned when the content grows.
    private struct BottomAnchored: ViewModifier {
        func body(content: Content) -> some View {
            content.defaultScrollAnchor(.bottom)
        }
    }
}

private struct ScrollsByRowKey: EnvironmentKey {
    static let defaultValue = false
}

private struct GlidesAnywayKey: EnvironmentKey {
    static let defaultValue = false
}

private struct TakesFocusKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Take macOS 14's way to the end on a newer system too; for the tests.
    var transcriptScrollsByRow: Bool {
        get { self[ScrollsByRowKey.self] }
        set { self[ScrollsByRowKey.self] = newValue }
    }

    /// Glide although the window does not report itself drawing; for the tests, whose
    /// windows never do.
    var transcriptGlidesAnyway: Bool {
        get { self[GlidesAnywayKey.self] }
        set { self[GlidesAnywayKey.self] = newValue }
    }

    /// The transcript's list takes focus when it appears: the sub-agent sheet's (6.18), so
    /// the arrows, Page Up and Down, Home, End, Enter, Space and Mod+C work at once.
    var transcriptTakesFocus: Bool {
        get { self[TakesFocusKey.self] }
        set { self[TakesFocusKey.self] = newValue }
    }
}

/// macOS 15 and later: a jump glides to the bottom edge; a pass after it, when the view
/// stopped short or went past the end, puts the view on the end as measured. The view
/// starts at its end; when the content grows it stays where it is, and while it
/// follows, the follow glide takes it to the new end (in the reduced tier the end stays
/// pinned instead).
@available(macOS 15, *)
private struct EdgeScroll: View {
    let model: TranscriptModel
    let approvals: ApprovalsModel?
    @State private var position = ScrollPosition(idType: Int.self)
    /// The window is on screen and drawing: only then do animations run and complete.
    @State private var drawing = false
    @Environment(\.look) private var look
    @Environment(\.transcriptGlidesAnyway) private var glidesAnyway

    var body: some View {
        let glides = (drawing || glidesAnyway) && !look.reducesMotion
        TranscriptScroller(
            model: model, approvals: approvals,
            position: Positioned(position: $position, pinned: !glides),
            glider: glides ? glider : nil, place: place
        ) {
            proxy, jump in
            if jump {
                // The user's scrolling sets the position, so this is always a change.
                position.scrollTo(edge: .bottom)
            } else {
                proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom)
            }
        }
        .background(WindowProbe { drawing = $0 })
    }

    private var glider: Glider {
        let position = $position
        return Glider(
            glide: { animation, done in
                withAnimation(animation, completionCriteria: .logicallyComplete) {
                    position.wrappedValue.scrollTo(edge: .bottom)
                } completion: {
                    done()
                }
            },
            jump: place)
    }

    /// Puts the view's top at `y` at once, with no animation.
    private var place: @MainActor (_ y: Double) -> Void {
        let position = $position
        return { y in
            var t = Transaction(animation: nil)
            t.disablesAnimations = true
            withTransaction(t) { position.wrappedValue.scrollTo(y: CGFloat(y)) }
        }
    }

    private struct Positioned: ViewModifier {
        @Binding var position: ScrollPosition
        /// The end stays pinned as the content grows (no glide).
        let pinned: Bool

        func body(content: Content) -> some View {
            content
                .scrollPosition($position)
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .defaultScrollAnchor(.bottom, for: .alignment)
                .defaultScrollAnchor(pinned ? .bottom : .top, for: .sizeChanges)
        }
    }
}

/// The scroll view, its samples and the pill; `toEnd` scrolls to the end at once, for a
/// jump (`true`) or for another pass after one (`false`); `glider`, when there is one,
/// glides instead; `place`, when there is one, puts the view's top at a measured offset;
/// `placesByScrollView` (macOS 14) places the view at the end through the AppKit scroll
/// view, and `toEnd` runs only where that cannot be reached.
private struct TranscriptScroller<Position: ViewModifier>: View {
    let model: TranscriptModel
    let approvals: ApprovalsModel?
    let position: Position
    let glider: Glider?
    let place: (@MainActor (_ y: Double) -> Void)?
    var placesByScrollView = false
    let toEnd: @MainActor (ScrollViewProxy, _ jump: Bool) -> Void
    @State private var tracker = ScrollTracker()
    /// The dip of a fade-through (1.7 #8): the column is hidden while the view moves.
    @State private var faded = false
    /// F6 onto the transcript (7.2): the scroll view takes focus, so the arrow keys and
    /// Page Up and Down scroll it.
    @FocusState private var focused: Bool
    @Environment(WindowModel.self) private var window: WindowModel?
    @Environment(\.transcriptProbe) private var probe
    /// False while the screen is a kept one, hidden (`KeptScreens`).
    @Environment(\.isEnabled) private var enabled
    @Environment(\.transcriptTakesFocus) private var takesFocus

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                TranscriptColumn(model: model, approvals: approvals)
                    .environment(\.transcriptAnchor, tracker)
                    .background(alignment: .top) {
                        ScrollViewProbe(
                            found: { scrollView in
                                tracker.scrollView = scrollView
                                probe?.found(scrollView, in: ObjectIdentifier(model))
                            },
                            live: liveScroll(proxy)
                        )
                        .frame(width: 0, height: 0)
                    }
                    .onGeometryChange(for: CGRect.self) { geometry in
                        geometry.frame(in: .scrollView)
                    } action: { frame in
                        tracker.content = frame
                        measured(proxy)
                    }
                    .opacity(faded ? 0 : 1)
            }
            .modifier(position)
            .modifier(HandWatch(tracker: tracker) { released(proxy) })
            .onGeometryChange(for: CGFloat.self) { geometry in
                geometry.size.height
            } action: { height in
                tracker.viewport = height
                measured(proxy)
            }
            .overlay(alignment: .bottom) {
                PillOverlay(model: model) { model.jumpToLatest() }
            }
            // The pill, End, ⌘↓ and a message sent all ask the model, which asks here.
            .onChange(of: model.endRequests) {
                jump(proxy)
            }
            // A page of earlier cells, or a trim, waits for the view: in it goes, the place
            // read kept.
            .onChange(of: model.staged) {
                tracker.stageWaits = true
                commitStaged()
            }
            // A kept screen is hidden by disabling it (L-04): shown again, it is where it
            // was left, whatever laid it out meanwhile (7.8), following or not as it was:
            // while hidden its samples change neither.
            .onChange(of: enabled) { _, shown in
                if shown {
                    tracker.screenShown(following: model.follow.following)
                } else {
                    tracker.screenHidden()
                }
            }
            // The user scrolled up: a follow glide in flight stops where the view is.
            .onChange(of: model.follow.following) { _, following in
                if !following { stopGlides() }
            }
            // ⌥↑ and ⌥↓: a message of the user's at the top of the view; the inspector's
            // "Show in the conversation": the row that holds the cell.
            .onChange(of: model.cellRequest) { _, request in
                guard let request else { return }
                proxy.scrollTo(request.row, anchor: .top)
            }
            .onKeyPress(.end) {
                model.jumpToLatest()
                return .handled
            }
            // Up and Down move between blocks, Enter and Space run the focused one's main
            // action, Mod+C copies a focused code block (6.1.3, 5.22).
            .onKeyPress(keys: [.upArrow, .downArrow, .return, .space], phases: .down) { press in
                guard focused, press.modifiers.isDisjoint(with: [.command, .option, .control])
                else { return .ignored }
                switch press.key {
                case .upArrow: model.moveFocus(down: false)
                case .downArrow: model.moveFocus(down: true)
                default: return TranscriptView.activate(model) ? .handled : .ignored
                }
                return .handled
            }
            .onCopyCommand(perform: copyFocused)
            .onChange(of: model.focus) { _, focus in
                guard let focus else { return }
                if focus.code != nil {
                    proxy.scrollTo(focus)
                } else {
                    proxy.scrollTo(focus.row)
                }
            }
            .onChange(of: focused) { _, now in
                if !now { model.clearFocus() }
            }
            // A click does not take focus from the composer; F6 does.
            .focusable(interactions: .activate)
            .focusEffectDisabled()
            .focused($focused)
            .onChange(of: window?.focusRequest?.serial) {
                if window?.focusRequest?.pane == .transcript { focused = true }
            }
            // A new scroll view starts at its end (`defaultScrollAnchor`); macOS 14 has no
            // way to put back where an earlier one was, so it follows from there.
            .onAppear {
                tracker.arrivalsAtStart = model.arrivals
                tracker.placer = place
                tracker.probe = probe
                tracker.tag = TranscriptProbe.tag(ObjectIdentifier(model))
                tracker.rowsExist = { !model.rows.isEmpty }
                tracker.rebaseEnded = { measured(proxy) }
                // Pages wait for this view to put them in (plan 3.3).
                model.commitsThroughView = true
                if !model.follow.following { model.jumpToLatest() }
                if takesFocus {
                    // On the next turn, once the view is in its window.
                    DispatchQueue.main.async { focused = true }
                }
            }
            .onDisappear {
                tracker.rebaseEnded = nil
                tracker.rowsExist = nil
                tracker.cancelRebase()
                tracker.stageWaits = false
                // With no view, pages go in at once, and one that waits goes in now.
                model.commitsThroughView = false
                model.commitStaged()
            }
        }
    }

    /// Where SwiftUI does not report the scroll phase (macOS 14), the scroll view's own
    /// live-scroll notifications say when the user's hand is on it.
    private func liveScroll(_ proxy: ScrollViewProxy) -> (@MainActor (Bool) -> Void)? {
        if #available(macOS 15, *) { return nil }
        return { user in
            if tracker.hand(user) { released(proxy) }
        }
    }

    /// The user let go: past the end, the view goes back onto it.
    private func released(_ proxy: ScrollViewProxy) {
        if let sample = tracker.sample, ScrollTracker.pastEnd(sample) > ScrollSample.epsilon {
            measured(proxy)
        }
    }

    /// A page or trim waits: in it goes now, unless a jump or a follow glide is in flight
    /// (the sample that lands it comes back here) or another is going in. The tracker
    /// remembers the place read first (`beginRebase`): the rows where they are, or the end
    /// while the view follows it.
    private func commitStaged() {
        guard tracker.stageWaits, tracker.hiddenAt == nil, !tracker.jumping,
            tracker.followTarget == nil, tracker.yieldToPage()
        else { return }
        tracker.stageWaits = false
        // Following, the end is held and the page goes in whole; else piece by piece.
        let following = model.follow.following
        let limit =
            following || tracker.shown.isEmpty
            ? Int.max : tracker.pieceLimit(cellsHeld: model.cells.count)
        tracker.beginRebase(following: following)
        let start = DispatchTime.now().uptimeNanoseconds
        let count = model.commitStaged(atMost: limit)
        let more = model.stagedCells > 0
        tracker.rebase?.pieceCells = count
        tracker.rebase?.morePieces = more
        if more { tracker.stageWaits = true }
        probe?.rebaseNote(
            tracker.tag + " commit: \(count) cells in "
                + String(
                    format: "%.1f ms", Double(DispatchTime.now().uptimeNanoseconds - start) / 1e6)
                + ", first held \(model.firstIndex), \(model.stagedCells) to come")
        if count == 0 { tracker.cancelRebase() }
    }

    /// Mod+C with a code block focused and nothing selected: all of it. `nil` (the menu's
    /// Copy disabled) otherwise.
    private var copyFocused: (() -> [NSItemProvider])? {
        guard focused, let text = model.focusedCopy else { return nil }
        return { [NSItemProvider(object: text as NSString)] }
    }

    /// A new sample: the model tells the user's scrolling from the scroll view's own, and
    /// while it follows, the end is kept in view: by the follow glide where there is one,
    /// else at once. A jump's glide ends at the end, or when the passes run out. While a
    /// page or trim goes in, and once after, samples are `rebased`.
    private func measured(_ proxy: ScrollViewProxy) {
        guard let sample = tracker.sample else { return }
        probe?.measured(sample, in: ObjectIdentifier(model))
        if sample.viewHeight > 0, tracker.hiddenAt == nil {
            if tracker.shown.isEmpty {
                tracker.stillBlank = { placeByRow(proxy) }
            } else {
                tracker.placedByRow = 0
            }
            tracker.nudgeIfBlank(rowsExist: !model.rows.isEmpty)
        }
        if tracker.hiddenAt != nil {
            // A kept screen, hidden: nobody reads or scrolls it, yet the stack may lay it
            // out anew meanwhile and the content change under the view. That is no scroll
            // and no growth: it neither stops nor resumes following, and nothing moves the
            // view; shown again, it goes back where it was left.
            tracker.sampledViewport = sample.viewHeight
            model.sampled(sample, rebased: true)
            probe?.traced(
                sample, placed: false, following: model.follow.following, rebased: true,
                in: ObjectIdentifier(model))
            return
        }
        if tracker.settlingByRow {
            // Placed by a row: the stack places its rows anew; geometry, not a scroll.
            tracker.sampledViewport = sample.viewHeight
            model.sampled(sample, rebased: true)
            probe?.traced(
                sample, placed: false, following: model.follow.following, rebased: true,
                in: ObjectIdentifier(model))
            return
        }
        if let rebase = tracker.rebase, rebase.end, let held = tracker.heldSample,
            sample.scroll(since: held) == .up, !tracker.placedHere(sample)
        {
            // The user scrolled up while the end was held for a page: the hold gives way at
            // once, and the scroll stops following. A move the app made (a nudge of a blank
            // view) is not theirs.
            tracker.cancelRebase()
            tracker.heldSample = nil
            probe?.rebaseNote(tracker.tag + " rebase: the user scrolled up: the end is let go")
            measuredOrdinary(sample, proxy)
            return
        }
        if tracker.rebase != nil {
            // The tracker holds the place read (the end, while following); the follow
            // machine takes the geometry and nothing else: no scroll, no growth, no glide.
            tracker.heldSample = sample
            tracker.rebaseSampled(sample)
            tracker.sampledViewport = sample.viewHeight
            model.sampled(sample, rebased: true)
            probe?.traced(
                sample, placed: false, following: model.follow.following, rebased: true,
                in: ObjectIdentifier(model))
            return
        }
        if tracker.rebasedNext {
            rebased(sample, proxy)
            return
        }
        tracker.heldSample = nil
        measuredOrdinary(sample, proxy)
        commitStaged()
    }

    /// The first sample after a page or trim went in: the geometry is replaced, and it is
    /// neither a scroll nor growth (a page never stops or resumes following). The scroll
    /// view settles on whole points, so a sample a fraction of a point from this one is
    /// still the app's. A view that follows and is off the end goes onto it.
    private func rebased(_ sample: ScrollSample, _ proxy: ScrollViewProxy) {
        tracker.rebasedNext = false
        tracker.sampledViewport = sample.viewHeight
        tracker.placements = []
        tracker.placing(sample.offset)
        model.sampled(sample, rebased: true)
        probe?.traced(
            sample, placed: false, following: model.follow.following, rebased: true,
            in: ObjectIdentifier(model))
        if model.follow.following, abs(sample.distanceFromEnd) > ScrollSample.epsilon,
            !tracker.userScrolling, morePasses
        {
            tracker.passes += 1
            pass(proxy)
        }
        // The sentinel still laid out: the next page now.
        if tracker.sentinelShown, model.hasEarlier { model.topReached() }
        commitStaged()
    }

    /// An ordinary sample (`measured`).
    private func measuredOrdinary(_ sample: ScrollSample, _ proxy: ScrollViewProxy) {
        let resized = tracker.sampledViewport.map { $0 != sample.viewHeight } ?? true
        tracker.sampledViewport = sample.viewHeight
        let placed = tracker.byApp(sample)
        model.sampled(sample, placed: placed)
        // Not following, nothing else holding it: the top visible block is kept in place.
        tracker.keepsRead = !model.follow.following
        if tracker.keepsRead { tracker.noteRead() } else { tracker.read = nil }
        probe?.traced(
            sample, placed: placed, following: model.follow.following,
            in: ObjectIdentifier(model))
        if tracker.jumping {
            // A jump is over once the view is at the end, whenever its completion comes.
            guard sample.distanceFromEnd <= ScrollSample.epsilon, !faded else { return }
            tracker.jumping = false
            tracker.jumpSerial &+= 1
            afterLanding(proxy, serial: tracker.jumpSerial, tries: ScrollTracker.landingLooks)
        }
        if sample.distanceFromEnd <= ScrollSample.epsilon {
            tracker.followTarget = nil
            tracker.followGlides = 0
            if model.follow.gliding { model.glideEnded() }
            let past = ScrollTracker.pastEnd(sample) > ScrollSample.epsilon
            if past, model.follow.following, !tracker.userScrolling, !resized {
                backOntoEnd(proxy)
            } else if past, !tracker.userScrolling, !resized, tracker.rebase == nil {
                // Not following, and the content came out shorter under the view (rows
                // below it measured anew): the view goes back onto the end, as the app's
                // own placement, so it neither shows empty space nor resumes following.
                tracker.passes = 0
                let y = max(0, sample.contentHeight - sample.viewHeight)
                let inset = (tracker.liveOffset ?? sample.offset) - sample.offset
                probe?.rebaseNote(
                    tracker.tag + " past the end by \(ScrollTracker.pastEnd(sample)), not "
                        + "following: back onto it")
                tracker.placing(y)
                tracker.place(at: y + inset)
            } else {
                tracker.passes = 0
            }
        } else if model.follow.following, !model.follow.gliding, let glider,
            tracker.followGlides < ScrollTracker.maxPasses,
            model.arrivals != tracker.arrivalsAtStart
        {
            follow(sample, glider, proxy)
        } else if model.follow.following, morePasses {
            tracker.passes += 1
            pass(proxy)
        } else if model.follow.gliding {
            model.glideEnded()
        }
    }

    /// The follow glide (1.7 #7): the view springs to the new end on `smooth`, at most
    /// `follow_max_speed`. A glide already heading for this end is left to fly; content
    /// that grew retargets it, and the spring keeps its speed.
    private func follow(_ sample: ScrollSample, _ glider: Glider, _ proxy: ScrollViewProxy) {
        let content = sample.contentHeight
        if let target = tracker.followTarget, content <= target + ScrollSample.epsilon { return }
        tracker.followTarget = content
        tracker.followGlides += 1
        let reach = Glider.followReach
        if sample.distanceFromEnd > reach {
            tracker.placing(content - sample.viewHeight - reach)
            glider.jump(content - sample.viewHeight - reach)
        }
        tracker.placing(content - sample.viewHeight)
        let spring = MotionSpring.smooth
        let done = { @MainActor in
            // Landed, or stopped short as the stack learned the rows' heights: look again.
            guard tracker.followTarget == content else { return }
            tracker.followTarget = nil
            measured(proxy)
        }
        glider.glide(.spring(response: spring.response, dampingFraction: spring.dampingFraction)) {
            done()
        }
        // A window that does not draw runs no animation and completes none.
        after(Glider.settleSeconds, done)
    }

    /// The view is past the end, over empty space: a scroll to the end (a jump, a glide, a
    /// pass) went by the stack's estimate of rows it had not laid out, and they came out
    /// shorter; or the content shrank under the view. The scroll view keeps an offset past
    /// its content, so the view goes back onto the end at once.
    private func backOntoEnd(_ proxy: ScrollViewProxy) {
        guard morePasses else { return }
        tracker.passes += 1
        pass(proxy)
    }

    /// The view is blank (rows exist, none laid out) and a nudge did not mend it: the stack's
    /// places for its rows are stale. A page went in above them and the stack estimated the
    /// rows put in from the tall ones it had measured, so its column runs on far past the
    /// rows it lays out, and the end of the column, where a view that follows is held, is
    /// empty. A scroll to a row makes the stack place its rows from that row: the last, at
    /// the bottom, for a view that follows; else the row read, if known. Its samples while
    /// the stack settles are geometry, not scrolls; then a view that follows goes onto the
    /// end as measured.
    private func placeByRow(_ proxy: ScrollViewProxy) {
        // A page or a screen shown again holds the place itself, and a jump takes the
        // view: none is undone.
        guard tracker.rebase == nil, !tracker.jumping, !tracker.userScrolling,
            let last = model.rows.last?.id
        else { return }
        let following = model.follow.following
        let read = tracker.read.map(\.id).flatMap { id in
            model.rows.contains { $0.id == id } ? id : nil
        }
        // Scrolled up with no row read known: where the reader was is not known, and the
        // end is not where they were; the view is left to the stack.
        guard let id = following ? last : read else { return }
        probe?.rebaseNote(
            tracker.tag + " blank after a nudge: placed by row \(id)"
                + (following ? ", following" : ""))
        tracker.settleByRow()
        proxy.scrollTo(id, anchor: following ? .bottom : .top)
    }

    /// A pass that places the view moves it only to where the end was measured, so each
    /// new measure may take another, until the view is at the end and the measure holds; a
    /// scroll to a row is given `maxPasses`.
    private var morePasses: Bool {
        place != nil || placesAtEnd || tracker.passes < ScrollTracker.maxPasses
    }

    /// macOS 14's way has its scroll view to place the view by.
    private var placesAtEnd: Bool {
        placesByScrollView && tracker.scrollView != nil
    }

    /// Another scroll to the end, at once. Where the view can be placed, it goes to the end
    /// as measured: a scroll to a row goes on resolving as the stack lays rows out, so it
    /// could take the view back to the end after the user scrolled away. Else to the space
    /// under the last block.
    private func pass(_ proxy: ScrollViewProxy) {
        if placesByScrollView, tracker.placeAtEnd() { return }
        guard let place, let sample = tracker.sample else {
            toEnd(proxy, false)
            return
        }
        let y = max(0, sample.contentHeight - sample.viewHeight)
        tracker.placing(y)
        place(y)
    }

    /// Runs `body` once, `seconds` from now: a timer, not frames.
    private func after(_ seconds: Double, _ body: @escaping @MainActor () -> Void) {
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(seconds))
            body()
        }
    }

    /// The user took the view: a glide in flight stops where the view is, and a jump's
    /// fade-through comes back.
    private func stopGlides() {
        if tracker.jumping {
            tracker.jumping = false
            tracker.jumpSerial &+= 1
            if faded { faded = false }
        }
        guard tracker.followTarget != nil, let glider, let sample = tracker.sample else { return }
        tracker.followTarget = nil
        glider.jump(sample.offset)
    }

    /// The pill, End, ⌘↓ or a message sent (1.7 #8): a glide of at most `page_ms` to the
    /// end; farther than three views, a 120 ms fade-through; with no glider, at once.
    private func jump(_ proxy: ScrollViewProxy) {
        tracker.passes = 0
        tracker.followTarget = nil
        // The place held for a page gives way: the view goes to the end. A hand the scroll
        // view never said was let go is let go: the jump is the user's.
        tracker.cancelRebase()
        _ = tracker.hand(false)
        guard let glider, let sample = tracker.sample else {
            if !(placesByScrollView && tracker.placeAtEnd()) { toEnd(proxy, true) }
            // Already at the end: nothing will move, so the glide is over.
            if let sample = tracker.sample, sample.distanceFromEnd <= ScrollSample.epsilon {
                model.glideEnded()
            }
            return
        }
        let distance = sample.distanceFromEnd
        guard distance > ScrollSample.epsilon else {
            model.glideEnded()
            return
        }
        tracker.jumping = true
        tracker.jumpSerial &+= 1
        tracker.placing(max(0, sample.contentHeight - sample.viewHeight))
        let serial = tracker.jumpSerial
        // A window that does not draw completes no animation: land anyway.
        after(Glider.settleSeconds) {
            guard tracker.jumping, tracker.jumpSerial == serial else { return }
            faded = false
            pass(proxy)
            landed(proxy)
        }
        if Glider.fadesThrough(distance: distance, view: sample.viewHeight) {
            let half = Double(Tokens.Motion.fadeThroughMs) / 2000
            withAnimation(.linear(duration: half), completionCriteria: .logicallyComplete) {
                faded = true
            } completion: {
                guard tracker.jumpSerial == serial else { return }
                toEnd(proxy, true)
                withAnimation(.linear(duration: half), completionCriteria: .logicallyComplete) {
                    faded = false
                } completion: {
                    if tracker.jumpSerial == serial { landed(proxy) }
                }
            }
        } else {
            let e = Tokens.Motion.Easing.inOut
            let curve = Animation.timingCurve(
                e[0], e[1], e[2], e[3], duration: Glider.jumpSeconds(distance))
            glider.glide(curve) { if tracker.jumpSerial == serial { landed(proxy) } }
        }
    }

    /// A jump's glide or fade-through is over: at the end it ends; short of it (rows below
    /// were estimated), the passes take the view the rest of the way.
    private func landed(_ proxy: ScrollViewProxy) {
        guard tracker.jumping else { return }
        tracker.jumping = false
        measured(proxy)
        afterLanding(proxy, serial: tracker.jumpSerial, tries: ScrollTracker.landingLooks)
    }

    /// However a jump's samples went (one taken while faded, or none after the content
    /// shrank under the view), a view that follows is not left off its end. At its end
    /// with no row in its range (`ScrollTracker.nothingInView`: the stack's column runs on
    /// past the rows it lays out, and a row it keeps alive far above counts as shown), it
    /// is placed by its last row. Looked at `landingWait` after it landed and after each
    /// placement has settled, `tries` times at most, so the end shows within a fraction of
    /// a second.
    private func afterLanding(
        _ proxy: ScrollViewProxy, serial: Int, tries: Int,
        wait: Double = ScrollTracker.landingWait
    ) {
        after(wait) {
            guard tries > 0, tracker.jumpSerial == serial, !tracker.jumping,
                !tracker.userScrolling, tracker.rebase == nil, model.follow.following,
                let sample = tracker.sample
            else { return }
            if tracker.settlingByRow {
                afterLanding(proxy, serial: serial, tries: tries, wait: 0.05)
                return
            }
            if abs(sample.distanceFromEnd) > ScrollSample.epsilon {
                probe?.rebaseNote(
                    tracker.tag + " landed \(sample.distanceFromEnd) from the end: onto it")
                pass(proxy)
            } else if !model.rows.isEmpty, tracker.nothingInView {
                probe?.rebaseNote(tracker.tag + " landed on the end with no row in view")
                placeByRow(proxy)
            } else {
                return
            }
            afterLanding(proxy, serial: serial, tries: tries - 1)
        }
    }
}

/// Keeps `ScrollTracker.userScrolling` to the scroll view's phase, on macOS 15 and later:
/// a drag, a wheel and the momentum and bounce after them are the user's. `released` runs
/// when the user lets go. On macOS 14, which does not tell, `ScrollViewProbe` hears the
/// scroll view's live-scroll notifications instead.
private struct HandWatch: ViewModifier {
    let tracker: ScrollTracker
    let released: @MainActor () -> Void

    func body(content: Content) -> some View {
        if #available(macOS 15, *) {
            content.onScrollPhaseChange { _, phase in
                let user = phase == .tracking || phase == .interacting || phase == .decelerating
                if tracker.hand(user) { released() }
            }
        } else {
            content
        }
    }
}

/// Says whether the window the view is in is on screen and drawing, when that changes:
/// once on entering a window and on each change of its occlusion.
private struct WindowProbe: NSViewRepresentable {
    let drawing: @MainActor (Bool) -> Void

    func makeNSView(context: Context) -> Probe {
        let view = Probe()
        view.report = drawing
        return view
    }

    func updateNSView(_ view: Probe, context: Context) {
        view.report = drawing
    }

    final class Probe: NSView {
        var report: (@MainActor (Bool) -> Void)?
        private var observer: NSObjectProtocol?
        private var last: Bool?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let observer { NotificationCenter.default.removeObserver(observer) }
            observer = nil
            guard let window else { return }
            observer = NotificationCenter.default.addObserver(
                forName: NSWindow.didChangeOcclusionStateNotification, object: window,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.update() }
            }
            update()
        }

        private func update() {
            let now = window?.occlusionState.contains(.visible) ?? false
            guard now != last else { return }
            last = now
            let report = report
            // Not during the view update that moved it into the window.
            DispatchQueue.main.async { report?(now) }
        }
    }
}

/// The pill, 12 above the transcript's bottom edge while the view is away from the end.
private struct PillOverlay: View {
    let model: TranscriptModel
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Group {
            if let pill = model.pill {
                JumpPillButton(pill: pill, action: action)
                    .padding(.bottom, Tokens.Space.sp12)
                    .transition(PillOverlay.transition(look))
            }
        }
        .animation(look.spring(.snappy), value: model.pill)
    }

    /// The pill rises 8 pt, fades in and scales from 0.96 on `snappy`; it leaves by fading
    /// over `fast_ms` (1.7 #9).
    static func transition(_ look: Look) -> AnyTransition {
        .asymmetric(
            insertion: .opacity
                .combined(with: .scale(scale: Tokens.Motion.pillScale, anchor: .bottom))
                .combined(with: .offset(y: Tokens.Motion.pillRise))
                .animation(look.spring(.snappy)),
            removal: .opacity.animation(look.exitAnimation))
    }
}

/// The rows in the column: while earlier cells exist, the top sentinel first; then each
/// row with the gap above it, and 16 of space at the end.
struct TranscriptColumn: View {
    let model: TranscriptModel
    var approvals: ApprovalsModel? = nil
    @Environment(\.look) private var look

    /// The space above the first block and below the last (6.1.3).
    nonisolated static let edge: CGFloat = Tokens.Space.sp16
    /// The coordinate space of the stack, which the rows report their tops in: a row's top
    /// moves in it only when something above the row changes height.
    nonisolated static let space = "transcript.column"

    var body: some View {
        let firstID = model.rows.first?.id
        LazyVStack(alignment: .leading, spacing: 0) {
            if model.hasEarlier {
                TopSentinel(model: model)
                    .padding(.bottom, look.size.blockGap)
            }
            ForEach(model.rows) { row in
                TranscriptRowView(
                    model: model, row: row, isFirst: row.id == firstID,
                    railAbove: model.railFromAbove.contains(row.id),
                    railBelow: model.railToBelow.contains(row.id))
            }
            if let approvals {
                CardSlot(model: model, approvals: approvals, below: firstID != nil)
            }
            Color.clear
                .frame(height: TranscriptColumn.edge)
                .id(TranscriptScroll.endID)
        }
        .coordinateSpace(.named(TranscriptColumn.space))
        .padding(.top, TranscriptColumn.edge)
        .modifier(ColumnWidth())
    }
}

/// The card that waits, always the last block (5.21). It arrives rising 12; answered, it
/// folds up into its tool row, whose glyph pops (1.7 #17). The animation is the card's
/// alone, so the rows above it never move with it.
private struct CardSlot: View {
    let model: TranscriptModel
    let approvals: ApprovalsModel
    /// Blocks come before it: the block gap above it.
    let below: Bool
    @Environment(\.look) private var look

    /// How the card comes and goes.
    static let transition = AnyTransition.asymmetric(
        insertion: .opacity.combined(with: .offset(y: Tokens.Motion.rise)),
        removal: .opacity.combined(with: .scale(scale: 0.96, anchor: .top)))

    var body: some View {
        VStack(spacing: 0) {
            if approvals.current != nil {
                ApprovalsView(model: approvals, windowKeys: false)
                    .padding(.top, below ? look.size.blockGap : 0)
                    // Whether it waits below the view, for the pill (4.2).
                    .onGeometryChange(for: Double.self) { geometry in
                        Double(geometry.frame(in: .scrollView).maxY)
                    } action: { bottom in
                        model.cardMoved(bottom: bottom)
                    }
                    .onDisappear { model.cardMoved(bottom: nil) }
                    .transition(CardSlot.transition)
            }
        }
        .animation(look.animation(.base), value: approvals.current?.id)
        .id(TranscriptScroll.cardID)
    }
}

/// Centres the column: at most `layout.column` wide, with `column_pad` at each side, or
/// `column_pad_min` in a chat area narrower than `column_pad_narrow_below`.
struct ColumnWidth: ViewModifier {
    func body(content: Content) -> some View {
        ColumnLayout { content }
    }
}

struct ColumnLayout: Layout {
    static func pad(for width: CGFloat) -> CGFloat {
        width < Tokens.Layout.columnPadNarrowBelow
            ? Tokens.Layout.columnPadMin : Tokens.Layout.columnPad
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let width = proposal.width ?? Tokens.Layout.column + 2 * Tokens.Layout.columnPad
        let inner = min(Tokens.Layout.column, max(0, width - 2 * Self.pad(for: width)))
        let size = child.sizeThatFits(ProposedViewSize(width: inner, height: proposal.height))
        return CGSize(width: width, height: size.height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        guard let child = subviews.first else { return }
        let inner = min(
            Tokens.Layout.column, max(0, bounds.width - 2 * Self.pad(for: bounds.width)))
        child.place(
            at: CGPoint(x: bounds.midX - inner / 2, y: bounds.minY),
            proposal: ProposedViewSize(width: inner, height: bounds.height))
    }
}

/// One row: `turn_gap` above a user message, `step_gap` above a step that follows a step,
/// `block_gap` above anything else (plan-design-pass 2.2): prose, then a tight cluster of
/// steps, then prose.
struct TranscriptRowView: View {
    let model: TranscriptModel
    let row: TranscriptRow
    let isFirst: Bool
    /// A step whose rail joins the step above, and the step below (5.20).
    var railAbove = false
    var railBelow = false
    @Environment(\.look) private var look
    @Environment(\.transcriptProbe) private var probe

    var body: some View {
        let _ = probe?.made(row.id, in: ObjectIdentifier(model))
        let focused = model.focus == TranscriptFocus(row: row.id)
        content
            .focusRing(focused, corner: Tokens.Radius.md)
            .modifier(BlockHandle(model: model, row: row, focused: focused))
            // Its content's top, for keeping the place read across a page
            // (`TranscriptAnchor`): inside the gap, which the first row held gains when a
            // page goes in above it, so every row below a page moves by the same height.
            .modifier(RowTop(id: row.id, model: model))
            .padding(.top, isFirst ? 0 : gap)
            .onAppear {
                probe?.appeared(row.id, in: ObjectIdentifier(model))
                model.rowAppeared(row.firstIndex)
            }
            .onDisappear {
                probe?.disappeared(row.id, in: ObjectIdentifier(model))
                model.rowDisappeared(row.firstIndex)
            }
    }

    private var gap: CGFloat {
        if model.cell(at: row.firstIndex)?.kind == .user { return look.size.turnGap }
        return railAbove ? look.size.stepGap : look.size.blockGap
    }

    @ViewBuilder private var content: some View {
        switch row {
        case .cell(let index):
            if let cell = model.cell(at: index) {
                CellView(model: model, cell: cell)
            }
        case .group(let group):
            ToolGroupView(model: model, group: group)
        case .step(let step):
            StepView(
                model: model, step: step, railAbove: railAbove, railBelow: railBelow,
                gapAbove: isFirst ? 0 : gap)
        }
    }
}

/// A cell as the block of its kind (5.19 to 5.21).
struct CellView: View {
    let model: TranscriptModel
    let cell: CellModel

    var body: some View {
        switch cell.kind {
        case .user:
            UserMessageView(model: model, cell: cell)
        case .assistant:
            VStack(alignment: .leading, spacing: 0) {
                AssistantMessageView(model: model, cell: cell)
                // The pages the answer cited, under it (web search).
                if let sources = cell.sources, !sources.isEmpty {
                    SourcesRow(sources: sources)
                }
                if model.replyEnds.contains(cell.index) {
                    // A guest's reply line says no cost: the sub-agent's is the parent's.
                    ReplyLine(
                        model: model, end: cell.index,
                        latest: !model.isGuest && model.latestReplyEnd == cell.index)
                }
            }
        case .thinking:
            ReasoningRow(model: model, cell: cell)
        case .tool:
            ToolCellView(model: model, cell: cell)
        case .notice:
            NoticeView(model: model, cell: cell)
        // A progress note on its own row (with steps, it is its step's title).
        case .note:
            NoteLine(cell: cell)
        case .report:
            ReportCard(model: model, cell: cell)
        case .divider:
            DividerView(text: cell.text)
        case .unknown:
            EmptyView()
        }
    }
}

/// Three skeleton blocks while the session attaches (6.1.3); the skeleton itself waits
/// 150 ms before it shows.
struct TranscriptSkeleton: View {
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: look.size.blockGap) {
            ForEach(0..<3, id: \.self) { _ in Skeleton() }
        }
        .padding(.vertical, TranscriptColumn.edge)
        .modifier(ColumnWidth())
        .frame(maxHeight: .infinity, alignment: .bottom)
    }
}
