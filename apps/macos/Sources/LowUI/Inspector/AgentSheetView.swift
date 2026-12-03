import AppKit
import LowModels
import LowProtocol
import SwiftUI

// The sub-agent sheet (ui-spec 6.18; the plan for seamless history, 5.3 and 5.4): one
// sub-agent's conversation, as it runs or as it ended, LOW's own modal over `scrim`, not a
// system sheet, so a click outside closes it.
//
//     ┌──────────────────────────────────────────────────────────────────────────┐
//     │ ● Find where tokens are made              [● Live]   ‹  2 of 3  ›    [×] │ head 60
//     │   Sub-agent · Turn 6 · fable-5.2 · 0:42 · 12 of 25 steps · 18.2K of 300K │
//     ├──────────────────────────────────────────────────────────────────────────┤
//     │   the chat's own transcript, as a guest (`TranscriptView`)               │ body
//     ├──────────────────────────────────────────────────────────────────────────┤
//     │ ◆ Needs approval · bash cargo test lexer                [Review in chat] │ strip 36
//     ├──────────────────────────────────────────────────────────────────────────┤
//     │ ◉ grep Token:: src · 18.2K tok   [Stop this sub-agent] [Show in chat] [Open log] │ foot 44
//     └──────────────────────────────────────────────────────────────────────────┘
//
// `AppModel.agentSheet` holds the one that is open; `agentSheetOverlay` mounts it over the
// workspace. While it is open the rest of the window is disabled and hidden from assistive
// technology (the session's own keys and the approval keys are held back); Esc, a click on
// the scrim and the close button close it, and focus goes back to what had it (7.2).

extension View {
    /// The sub-agent sheet over the workspace (ui-spec 6.18), above the toasts (4.3): the
    /// scrim, the sheet, its keys (Esc, `[`, `]`, S, C, L, End and ⌘↓), and focus kept for
    /// its close.
    public func agentSheetOverlay(_ app: AppModel) -> some View {
        modifier(AgentSheetOverlay(app: app))
    }
}

/// Mounts the sheet while `AppModel.agentSheet` is set.
struct AgentSheetOverlay: ViewModifier {
    let app: AppModel
    @State private var keys: AgentSheetKeys
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    /// `keys`: its own, or a test's.
    init(app: AppModel, keys: AgentSheetKeys = AgentSheetKeys()) {
        self.app = app
        _keys = State(initialValue: keys)
    }

    func body(content: Content) -> some View {
        let sheet = app.agentSheet
        let open = sheet != nil
        content
            // A modal (4.3, 8.3): what is under it takes no keys, no focus and no clicks,
            // and assistive technology reads the dialog alone.
            .disabled(open)
            .accessibilityHidden(open)
            .overlay {
                if sheet != nil {
                    Rectangle()
                        .fill(look.layer(.scrim))
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                        .transition(AgentSheetMotion.scrim(look))
                }
            }
            .overlay {
                if let sheet {
                    GeometryReader { geo in
                        let size = AgentSheetView.size(window: geo.size)
                        ZStack {
                            // A click on the scrim, outside the sheet, closes it (4.3).
                            ScrimHit { [app] in app.closeAgentSheet() }
                            AgentSheetView(
                                sheet: sheet, close: { [app] in app.closeAgentSheet() },
                                narrow: geo.size.width < Tokens.Layout.breakpointCompact,
                                width: size.width
                            )
                            .frame(width: size.width, height: size.height)
                        }
                        .frame(width: geo.size.width, height: geo.size.height)
                    }
                    .transition(AgentSheetMotion.sheet(look))
                }
            }
            .animation(AgentSheetMotion.arrival(look), value: open)
            .background(AgentSheetKeyMonitor(keys: keys))
            .onAppear {
                keys.app = app
                keys.keymap = keymap
                keys.watch()
            }
            .onChange(of: keymap) { _, new in keys.keymap = new }
            .onChange(of: open) { _, now in
                if !now { keys.restoreFocus() }
            }
    }
}

/// The scrim's click target, outside the sheet: a click there closes it. Not a stop for
/// focus, and not read by assistive technology (Esc and the close button are).
private struct ScrimHit: View {
    let close: () -> Void

    var body: some View {
        Button(action: close) {
            Color.clear.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .accessibilityHidden(true)
    }
}

/// How the sheet comes and goes (6.18): it arrives at `palette_scale` with a fade over
/// `base_ms` and leaves in `fast_ms`; in the reduced tier and low-memory mode it appears
/// and goes at once.
enum AgentSheetMotion {
    /// The arrival's animation; `nil` in the reduced tier (low-memory mode is in it).
    static func arrival(_ look: Look) -> Animation? { look.animation(.base) }

    /// The departure's: `fast_ms` on `easing.exit`, or `nil`.
    static func departure(_ look: Look) -> Animation? { look.exitAnimation }

    static func sheet(_ look: Look) -> AnyTransition {
        .asymmetric(
            insertion: .opacity
                .combined(with: .scale(scale: Tokens.Motion.paletteScale, anchor: .center))
                .animation(arrival(look)),
            removal: .opacity.animation(departure(look)))
    }

    static func scrim(_ look: Look) -> AnyTransition {
        .asymmetric(
            insertion: .opacity.animation(arrival(look)),
            removal: .opacity.animation(departure(look)))
    }
}

/// The sheet itself: its head, its body (the guest transcript, its notice, or the
/// skeleton), the strip while it waits, and its foot.
struct AgentSheetView: View {
    let sheet: AgentSheetModel
    let close: () -> Void
    /// The window is below `breakpoint_compact`: the head's second line keeps the model
    /// and the time.
    var narrow = false
    /// The sheet's width: below `footNarrow`, "Open log" goes into a `more` menu.
    var width: CGFloat = Tokens.Layout.agentSheetW
    @Environment(\.look) private var look

    /// The head's, the strip's and the foot's heights (6.18).
    static let headHeight: CGFloat = 60
    static let stripHeight: CGFloat = 36
    static let footHeight: CGFloat = 44
    /// Below this width the foot's "Open log" is in a `more` menu.
    static let footNarrow: CGFloat = 560
    /// The name of the foot's `more` menu.
    static let more = "More"

    /// The sheet's size in a window of `window` (6.18): `min(agent_sheet_w, window − 64)`
    /// by `min(agent_sheet_h, window − 64)`; below 640 wide, the window less 32.
    static func size(window: CGSize) -> CGSize {
        if window.width < Tokens.Layout.breakpointCompact {
            return CGSize(
                width: max(200, window.width - 32),
                height: max(120, min(Tokens.Layout.agentSheetH, window.height - 32)))
        }
        return CGSize(
            width: min(Tokens.Layout.agentSheetW, window.width - 64),
            height: max(120, min(Tokens.Layout.agentSheetH, window.height - 64)))
    }

    /// The dialog's role, name and value (8.3): "Sub-agent: {task}", the node as spoken.
    @MainActor static func descriptor(_ sheet: AgentSheetModel, nowMs: Int? = nil)
        -> A11yDescriptor
    {
        guard let head = sheet.head(nowMs: nowMs) else {
            return A11yDescriptor(.dialog, AgentWordsText.name(sheet.call))
        }
        return descriptor(head)
    }

    /// The dialog's descriptor from its head's words.
    static func descriptor(_ head: AgentSheetHead) -> A11yDescriptor {
        A11yDescriptor(.dialog, head.name, value: head.value)
    }

    /// The head's chip (6.18): its variant, glyph and the glyph's colour. The chip says its
    /// state in words, not colour alone.
    static func chip(_ chip: AgentSheetChip) -> (ChipVariant, Glyph, ColorRole) {
        switch chip {
        case .live: (.accent, .ringDot, .accent)
        case .queued: (.quiet, .clock, .textMuted)
        case .needsApproval: (.warn, .diamondFilled, .warning)
        case .done: (.quiet, .check, .successQuiet)
        case .failed: (.quiet, .cross, .errorQuiet)
        case .stopped: (.quiet, .dash, .textMuted)
        }
    }

    /// The head's time moves once a second only while it runs (3.8).
    @MainActor static func ticks(_ sheet: AgentSheetModel) -> Bool {
        guard let node = sheet.node else { return false }
        return node.status.isLive && node.startedMs != nil
    }

    var body: some View {
        VStack(spacing: 0) {
            Ticking(on: AgentSheetView.ticks(sheet), sheet: sheet) { nowMs in
                AgentSheetHeadView(sheet: sheet, nowMs: nowMs, narrow: narrow, close: close)
            }
            AgentSheetBody(sheet: sheet)
            if let needs = sheet.needs {
                AgentSheetStrip(words: needs.words) { sheet.reviewInChat() }
            }
            Ticking(on: AgentSheetView.ticks(sheet), sheet: sheet) { nowMs in
                AgentSheetFoot(sheet: sheet, nowMs: nowMs, wide: width >= AgentSheetView.footNarrow)
            }
        }
        .floatingSurface(.modal, corner: Tokens.Radius.xl)
        .accessibility(AgentSheetView.descriptor(sheet), grouping: .contain)
        // Said once, when the sub-agent ends while the sheet is open.
        .onChange(of: sheet.announcement) { old, new in
            if old == nil, let new { Announce.post(new) }
        }
    }
}

/// Its content at `now` in Unix ms, once a second while `on`, else once.
private struct Ticking<Content: View>: View {
    let on: Bool
    let sheet: AgentSheetModel
    @ViewBuilder let content: (Int) -> Content

    var body: some View {
        if on {
            TimelineView(.periodic(from: .now, by: 1)) { _ in content(sheet.nowMs) }
        } else {
            content(sheet.nowMs)
        }
    }
}

/// A 1 pt `border_subtle` line across the top or bottom of a part.
private struct SheetRule: View {
    @Environment(\.look) private var look

    var body: some View {
        Rectangle()
            .fill(look.color(.borderSubtle))
            .frame(height: Tokens.Stroke.hairline)
            .accessibilityHidden(true)
    }
}

/// The head (60, side padding 16, a `border_subtle` line under it, on `overlay`): the
/// status glyph, the task in `heading` on one line with its tooltip, the chip; "‹ 2 of 3 ›"
/// when the turn has other sub-agents; the close. Under them the facts in `small`
/// `text_muted`, tabular. A new state cross-fades the glyph and pops the chip in `fast_ms`.
struct AgentSheetHeadView: View {
    let sheet: AgentSheetModel
    let nowMs: Int
    let narrow: Bool
    let close: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let head = sheet.head(nowMs: nowMs)
        let title = head?.title ?? ""
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            HStack(spacing: Tokens.Space.sp8) {
                AgentGlyphView(glyph: head?.glyph ?? .queued)
                Text(title)
                    .lowFont(.heading)
                    .foregroundStyle(look.color(.textStrong))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(title)
                    .accessibilityHidden(true)
                if let chip = head?.chip {
                    chipView(chip)
                        .id(chip)
                        .transition(
                            .opacity.combined(with: .scale(scale: Tokens.Motion.popScale)))
                }
                Spacer(minLength: Tokens.Space.sp8)
                if let position = sheet.positionWords {
                    IconButton(.chevronLeft, name: A11y.previousSubAgent, size: .small) {
                        sheet.previous()
                    }
                    .disabled(!sheet.hasPrevious)
                    Text(position)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .fixedSize()
                        .accessibilityHidden(true)
                    IconButton(.chevronRight, name: A11y.nextSubAgent, size: .small) {
                        sheet.next()
                    }
                    .disabled(!sheet.hasNext)
                }
                IconButton(.close, name: A11y.closeSubAgentTranscript, size: .small, action: close)
            }
            .animation(look.animation(.fast), value: head?.chip)
            Text(head?.line(narrow: narrow) ?? "")
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .truncationMode(.tail)
                .padding(.leading, look.scaled(16) + Tokens.Space.sp8)
                .accessibilityHidden(true)
        }
        .padding(.horizontal, Tokens.Space.sp16)
        .frame(height: look.scaled(AgentSheetView.headHeight))
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(look.color(.overlay))
        .overlay(alignment: .bottom) { SheetRule() }
    }

    private func chipView(_ chip: AgentSheetChip) -> some View {
        let (variant, glyph, role) = AgentSheetView.chip(chip)
        var view = Chip(chip.label, variant: variant, mark: .glyph(glyph))
        view.markRole = role
        return view.fixedSize()
    }
}

/// The body, on `background` as the chat's: the guest transcript; its notice (queued, never
/// started, its log gone); or three skeleton blocks while it opens ("Loading" in low-memory
/// mode). Another sub-agent's content cross-fades in `fast_ms`.
struct AgentSheetBody: View {
    let sheet: AgentSheetModel
    @Environment(\.look) private var look

    var body: some View {
        ZStack {
            if let notice = sheet.notice {
                AgentSheetNoticeView(
                    notice: notice, showInChat: sheet.phase == .missing && notice.glyph == nil
                ) { sheet.showInChat() }
            } else if let transcript = sheet.transcript {
                TranscriptView(model: transcript, approvals: nil)
                    .environment(\.transcriptTakesFocus, true)
            } else if let error = sheet.lastError, sheet.phase == .opening {
                AgentSheetNoticeView(
                    notice: AgentSheetNotice(glyph: nil, title: "", line: error),
                    showInChat: false
                ) {}
            } else {
                TranscriptSkeleton()
            }
        }
        .id(sheet.call)
        .transition(.opacity.animation(look.animation(.fast)))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(look.color(.background))
        .animation(look.animation(.fast), value: sheet.call)
    }
}

/// The body's words in place of a transcript (6.18's states): `clock` at 20 in
/// `text_disabled` while queued, the title, its sentence; "Show in chat" when its log is
/// gone.
struct AgentSheetNoticeView: View {
    let notice: AgentSheetNotice
    let showInChat: Bool
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        VStack(spacing: 0) {
            if let glyph = notice.glyph {
                PathIcon(paths: glyph.glyph.shape, grid: 12, side: look.scaled(20))
                    .foregroundStyle(look.color(.textDisabled))
                    .accessibilityHidden(true)
                    .padding(.bottom, Tokens.Space.sp8)
            }
            if !notice.title.isEmpty {
                Text(notice.title)
                    .lowFont(.subheading)
                    .foregroundStyle(look.color(.text))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !notice.line.isEmpty {
                Text(notice.line)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.textMuted))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, Tokens.Space.sp4)
            }
            if showInChat {
                LowButton(AgentWordsText.showInChat, size: .small, action: action)
                    .padding(.top, Tokens.Space.sp12)
            }
        }
        .frame(maxWidth: Tokens.Layout.column)
        .padding(Tokens.Space.sp24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The strip (36, `warning_soft`) while one of its requests waits: "Needs approval · bash
/// cargo test lexer" and "Review in chat", which closes the sheet and brings the request to
/// the card. The sheet never answers a request.
struct AgentSheetStrip: View {
    let words: String
    let review: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowGlyph(.diamondFilled)
                .foregroundStyle(look.color(.warning))
                .frame(width: look.scaled(16))
            Text(words)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
            LowButton(AgentWordsText.reviewInChat, size: .small, action: review)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(AgentSheetView.stripHeight))
        .background(look.layer(.warningSoft))
        .overlay(alignment: .top) { SheetRule() }
    }
}

/// The foot (44, side padding 12, a `border_subtle` line over it, on `overlay`): at the
/// left, while it runs, the working indicator and what it does; else its glyph and its
/// totals. At the right "Stop this sub-agent" while it is live, "Show in chat", and "Open
/// log" (its menu: "Reveal in Finder", "Copy path"), in a `more` menu below 560 wide.
struct AgentSheetFoot: View {
    let sheet: AgentSheetModel
    let nowMs: Int
    let wide: Bool
    @Environment(\.look) private var look

    var body: some View {
        let head = sheet.head(nowMs: nowMs)
        HStack(spacing: Tokens.Space.sp8) {
            Group {
                if sheet.node?.status == .running {
                    WorkingIndicator()
                } else if let glyph = head?.glyph {
                    AgentGlyphView(glyph: glyph)
                }
            }
            .accessibilityHidden(true)
            Text(head?.foot ?? "")
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
            if sheet.canStop {
                LowButton(AgentWordsText.stopAgent, size: .small) { sheet.stop() }
                    .lowHelp(AgentWordsText.stopAgent + " (S)")
            }
            LowButton(AgentWordsText.showInChat, variant: .ghost, size: .small) {
                sheet.showInChat()
            }
            .lowHelp(AgentWordsText.showInChat + " (C)")
            if let log = sheet.log {
                if wide {
                    LowButton(AgentWordsText.openLog, variant: .ghost, size: .small) {
                        AgentFiles.open(log)
                    }
                    .lowContextMenu(AgentFiles.menu(log))
                    .lowHelp(AgentWordsText.openLog + " (L)")
                } else {
                    IconButton(
                        .more, name: AgentSheetView.more, size: .small, menu: AgentFiles.menu(log))
                }
            }
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(AgentSheetView.footHeight))
        .background(look.color(.overlay))
        .overlay(alignment: .top) { SheetRule() }
    }
}

// MARK: - Keys and focus

/// The sheet's keys (6.18, `low_view::keymap::local`), read in its window before any view
/// sees them while it is open: Esc closes it; `[` and `]` go to the turn's previous and next
/// sub-agent; S stops it, C shows it in the chat, L opens its log; End and ⌘↓ jump its
/// transcript to the latest. Text being typed keeps everything but Esc. It also keeps the
/// focus that was in the window when the sheet opened, and gives it back when it closes.
@MainActor final class AgentSheetKeys {
    /// What a key does in the sheet.
    enum Effect: Hashable, Sendable {
        case close
        case previous
        case next
        case stop
        case chat
        case log
        case latest
    }

    /// The local keys (`keymap::local`, `chords.json`): no action name, no modifier.
    static let previousKey = KeyChord(.character("["))
    static let nextKey = KeyChord(.character("]"))
    static let stopKey = KeyChord(.character("s"))
    static let chatKey = KeyChord(.character("c"))
    static let logKey = KeyChord(.character("l"))
    /// The Agents tab's key for "Open transcript".
    static let transcriptKey = KeyChord(.character("t"))

    /// What `chord` does in the sheet; `typing`: an editable text has focus.
    static func effect(of chord: KeyChord, typing: Bool, keymap: Keymap) -> Effect? {
        if chord == KeyChord(.escape) { return .close }
        guard !typing else { return nil }
        if chord == keymap.chord(.latest) { return .latest }
        if keymap.overrides[KeyAction.latest.rawValue] == nil,
            chord == KeyAction.latest.alternateChord
        {
            return .latest
        }
        // The letters read with or without Shift; the brackets without any modifier.
        guard chord.modifiers.isDisjoint(with: [.command, .control, .option]) else { return nil }
        let plain = KeyChord(chord.key)
        if chord.modifiers.isEmpty {
            if plain == previousKey { return .previous }
            if plain == nextKey { return .next }
        }
        switch plain {
        case stopKey: return .stop
        case chatKey: return .chat
        case logKey: return .log
        default: return nil
        }
    }

    weak var app: AppModel?
    var keymap = Keymap()
    private weak var window: NSWindow?
    private var monitor: Any?
    /// What had focus when the sheet opened, and the session on screen then.
    private weak var focusBefore: NSResponder?
    private var selectionBefore: SessionID?
    private var watching = false

    /// Carry out `effect` on the open sheet; whether it was taken.
    @discardableResult func perform(_ effect: Effect) -> Bool {
        guard let app, let sheet = app.agentSheet else { return false }
        switch effect {
        case .close:
            app.closeAgentSheet()
        case .previous:
            guard sheet.hasPrevious else { return false }
            sheet.previous()
        case .next:
            guard sheet.hasNext else { return false }
            sheet.next()
        case .stop:
            guard sheet.canStop else { return false }
            sheet.stop()
        case .chat:
            sheet.showInChat()
        case .log:
            guard let log = sheet.log else { return false }
            AgentFiles.open(log)
        case .latest:
            guard let transcript = sheet.transcript else { return false }
            transcript.jumpToLatest()
        }
        return true
    }

    /// A key in the window: whether the sheet took it.
    func handle(_ chord: KeyChord?, windowNumber: Int, typing: Bool) -> Bool {
        guard let chord, let window, windowNumber == window.windowNumber,
            app?.agentSheet != nil,
            let effect = AgentSheetKeys.effect(of: chord, typing: typing, keymap: keymap)
        else { return false }
        return perform(effect)
    }

    /// Listen to the keys of `window`, or stop when it is nil.
    func attach(to window: NSWindow?) {
        self.window = window
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        guard window != nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            let taken = MainActor.assumeIsolated { () -> Bool in
                guard let self, let window = self.window, event.window === window else {
                    return false
                }
                let text = window.firstResponder as? NSTextView
                let typing = text?.isEditable == true
                return self.handle(
                    KeyChord(event: event), windowNumber: event.windowNumber, typing: typing)
            }
            return taken ? nil : event
        }
    }

    /// Notes what has focus just before the sheet opens: the content under it is disabled
    /// as it opens, which can take the focus away first.
    func watch() {
        guard !watching, let app else { return }
        watching = true
        withObservationTracking {
            _ = app.agentSheet
        } onChange: { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                // Called before the change: none open yet means one opens.
                if self.app?.agentSheet == nil { self.saveFocus() }
                self.watching = false
                DispatchQueue.main.async { [weak self] in self?.watch() }
            }
        }
    }

    /// The sheet opens: remember what had focus (7.2).
    func saveFocus() {
        selectionBefore = app?.selection
        guard let window else {
            focusBefore = nil
            return
        }
        let responder = window.firstResponder
        // A field being edited: the field, not the window's shared editor.
        if let editor = responder as? NSTextView, editor.isFieldEditor,
            let field = editor.delegate as? NSResponder
        {
            focusBefore = field
        } else {
            focusBefore = responder === window ? nil : responder
        }
    }

    /// The sheet closed: focus goes back to what had it, once what is under the sheet takes
    /// focus again; not when the palette opened instead or another session is on screen.
    func restoreFocus() {
        let responder = focusBefore
        let selection = selectionBefore
        focusBefore = nil
        DispatchQueue.main.async { [weak self] in
            guard let self, let window = self.window, let responder, let app = self.app,
                app.agentSheet == nil, app.palette == nil, app.selection == selection
            else { return }
            if let view = responder as? NSView, view.window !== window { return }
            window.makeFirstResponder(responder)
        }
    }

    /// What had focus when the sheet opened, and the window whose keys it reads; for tests.
    var savedFocus: NSResponder? { focusBefore }
    var attachedWindow: NSWindow? { window }
}

/// Hands its window to `AgentSheetKeys`, which listens to that window's keys.
struct AgentSheetKeyMonitor: NSViewRepresentable {
    let keys: AgentSheetKeys

    func makeNSView(context: Context) -> Probe {
        let probe = Probe()
        probe.keys = keys
        return probe
    }

    func updateNSView(_ nsView: Probe, context: Context) {
        nsView.keys = keys
    }

    static func dismantleNSView(_ nsView: Probe, coordinator: ()) {
        nsView.keys?.attach(to: nil)
    }

    final class Probe: NSView {
        var keys: AgentSheetKeys?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            keys?.attach(to: window)
        }
    }
}
