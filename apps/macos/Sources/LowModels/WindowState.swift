import Foundation
import LowProtocol
import Observation

// What the main window remembers between runs (ui-spec 4.6), and the rule that decides
// which side panes are docked at a width (4.5). The state is kept in `UserDefaults`
// through `AppEnvironment.defaults`, as JSON under one key.

/// A session by its project, so it can be resumed.
public struct OpenRef: Codable, Hashable, Sendable {
    public var project: ProjectID
    public var id: SessionID

    public init(project: ProjectID, id: SessionID) {
        self.project = project
        self.id = id
    }
}

/// What the Session menu (9.2) and the palette's session actions (6.6, 7.1) ask of the
/// session on screen; `AppModel.request(_:)` hands each to the part that does it.
public enum SessionRequest: String, Hashable, Sendable {
    /// The composer's model picker.
    case chooseModel
    /// The composer's effort picker.
    case chooseEffort
    /// The Context tab's "Compact…" popover.
    case compact
    /// The rewind dialog for the last user message (6.10).
    case rewindLastTurn
    /// `reasoning.toggle`: show or hide reasoning.
    case toggleReasoning
    /// `tool.toggle_last`: open or close the last tool.
    case toggleLastTool
    /// `transcript.latest`: jump to the latest.
    case latest
    /// `transcript.prev_user`, `transcript.next_user`: the user's message before or after
    /// the one in view.
    case previousUserMessage
    case nextUserMessage
    /// `reply.copy`: copy the last reply.
    case copyReply
    /// `approval.allow_once`, `approval.allow_always`, `approval.deny`: the approval card's
    /// keys.
    case allowOnce
    case allowAlways
    case deny
    /// `composer.attach` (⇧⌘I), "Attach files": the chooser, for the composer (F5-07).
    case attachFiles
    /// `composer.files` (no default chord), "Go to the attached files": focus to the tray.
    case goToFiles
    /// `queued.send_now` (no default chord): steer the running turn with the first queued
    /// message (F5-05).
    case sendQueuedNow
}

/// The regions F6 moves through, in their order (7.2).
public enum Pane: String, CaseIterable, Hashable, Sendable {
    case sidebar
    case transcript
    case composer
    case inspector
}

// MARK: - The pane rule

/// The width classes of 4.5 as the macOS app has them; `compact` is the egui app's only.
public enum WidthClass: String, Hashable, Sendable {
    /// 1180 and wider: the sidebar and the inspector may both be docked.
    case wide
    /// 760 to 1180: one side pane at a time.
    case medium
    /// Below 760: on macOS the panes stay docked, one at a time.
    case narrow
}

/// How a side pane is shown at a width.
public enum PanePlacement: String, Hashable, Sendable {
    case hidden
    case docked
    /// Over the chat area: the egui app's narrow windows only. macOS never uses it.
    case drawer
}

/// Which side panes are shown, and how.
public struct PaneArrangement: Hashable, Sendable {
    public var sidebar: PanePlacement
    public var inspector: PanePlacement

    public init(sidebar: PanePlacement, inspector: PanePlacement) {
        self.sidebar = sidebar
        self.inspector = inspector
    }
}

/// The measurements of 4.4 and 4.5 the rule needs. They mirror `[layout]` of the token file
/// (LowUI's `Tokens.Layout`); a test keeps the two equal.
public enum PaneRule {
    public static let wideFrom: Double = 1180
    public static let mediumFrom: Double = 760
    /// The macOS window's smallest content size.
    public static let windowMinWidth: Double = 640
    public static let windowMinHeight: Double = 400
    public static let windowDefaultWidth: Double = 1280
    public static let windowDefaultHeight: Double = 800
    public static let sidebarMin: Double = 216
    public static let sidebarDefault: Double = 264
    public static let sidebarMax: Double = 420
    public static let inspectorMin: Double = 300
    public static let inspectorDefault: Double = 360
    public static let inspectorMax: Double = 640
    public static let chatMin: Double = 400

    public static func widthClass(_ width: Double) -> WidthClass {
        width >= wideFrom ? .wide : width >= mediumFrom ? .medium : .narrow
    }

    /// Both side panes may be docked only in a wide window.
    public static func bothFit(_ width: Double) -> Bool {
        widthClass(width) == .wide
    }

    /// The narrowest window the open panes fit in: the chat area's 400 and the smallest
    /// width of each open pane, and never below the window's minimum (640). The inspector
    /// alone needs 700.
    public static func minimumWidth(sidebar: Bool, inspector: Bool) -> Double {
        let panes = (sidebar ? sidebarMin : 0) + (inspector ? inspectorMin : 0)
        return max(windowMinWidth, chatMin + panes)
    }
}

/// Which side panes are open, and what the rule of 4.5 remembers: an inspector that a
/// narrowing window closed comes back when the window is wide again. The user's own closing
/// is never undone.
public struct Panes: Codable, Hashable, Sendable {
    public var sidebar = true
    /// Closed by default (4.4).
    public var inspector = false
    /// The window shrank out of the wide class with both panes open, so the inspector
    /// closed; it returns when the window is wide again.
    public var inspectorSuspended = false

    public init(sidebar: Bool = true, inspector: Bool = false, inspectorSuspended: Bool = false) {
        self.sidebar = sidebar
        self.inspector = inspector
        self.inspectorSuspended = inspectorSuspended
    }

    enum CodingKeys: String, CodingKey {
        case sidebar
        case inspector
        case inspectorSuspended = "inspector_suspended"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        sidebar = (try? c.decodeIfPresent(Bool.self, forKey: .sidebar)) ?? true
        inspector = (try? c.decodeIfPresent(Bool.self, forKey: .inspector)) ?? false
        inspectorSuspended =
            (try? c.decodeIfPresent(Bool.self, forKey: .inspectorSuspended)) ?? false
    }

    /// What is docked at a width. On macOS panes stay docked; outside the wide class only
    /// one of them is, and the inspector gives way.
    public func arrangement(at width: Double) -> PaneArrangement {
        let both = PaneRule.bothFit(width)
        return PaneArrangement(
            sidebar: sidebar ? .docked : .hidden,
            inspector: inspector && (both || !sidebar) ? .docked : .hidden)
    }

    /// The window's width changed (or was first measured).
    public mutating func resize(to width: Double) {
        if PaneRule.bothFit(width) {
            if inspectorSuspended {
                inspector = true
                inspectorSuspended = false
            }
        } else if sidebar && inspector {
            inspector = false
            inspectorSuspended = true
        }
    }

    /// The user opened or closed the sidebar. Opening it outside the wide class closes the
    /// inspector.
    public mutating func setSidebar(_ open: Bool, at width: Double) {
        sidebar = open
        if open && inspector && !PaneRule.bothFit(width) {
            inspector = false
            inspectorSuspended = false
        }
    }

    /// The user opened or closed the inspector. Opening it outside the wide class closes the
    /// sidebar. Returns the width the window must grow to, when it is too narrow for the
    /// panes now open (700 for the inspector alone).
    @discardableResult
    public mutating func setInspector(_ open: Bool, at width: Double) -> Double? {
        inspector = open
        inspectorSuspended = false
        if open && sidebar && !PaneRule.bothFit(width) {
            sidebar = false
        }
        let needed = PaneRule.minimumWidth(sidebar: sidebar, inspector: inspector)
        return open && width < needed ? needed : nil
    }
}

// MARK: - The saved state

/// Everything of 4.6 that the macOS app keeps itself. The window's size and position are
/// the system's (SwiftUI restores them); theme, text size and density are preferences.
public struct WindowState: Codable, Hashable, Sendable {
    public var panes = Panes()
    public var sidebarWidth = PaneRule.sidebarDefault
    public var inspectorWidth = PaneRule.inspectorDefault
    /// The tab shown for a session that has not chosen one.
    public var inspectorTab = InspectorTab.changes
    /// Each session's own tab (7.8), by session id.
    public var inspectorTabs: [String: InspectorTab] = [:]
    /// The inspector opened by itself once, or the user closed it: it never opens by itself
    /// again (4.4).
    public var inspectorAutoOpenDone = false
    /// `workspace` or `models`.
    public var route = "workspace"
    public var selection: OpenRef?
    /// Sessions shown, most recent last.
    public var recent: [OpenRef] = []
    /// Each session's view, where it is not the rich view.
    public var views: [String: ViewMode] = [:]
    /// Each session's unsent text.
    public var drafts: [String: String] = [:]
    /// The Review tab's view prefs: wrapping, trimming, review mode's layout.
    public var review = ReviewPrefs()

    /// How many sessions `recent` keeps (the switcher shows nine).
    public static let recentLimit = 20

    public init() {}

    enum CodingKeys: String, CodingKey {
        case panes
        case sidebarWidth = "sidebar_width"
        case inspectorWidth = "inspector_width"
        case inspectorTab = "inspector_tab"
        case inspectorTabs = "inspector_tabs"
        case inspectorAutoOpenDone = "inspector_auto_open_done"
        case route
        case selection
        case recent
        case views
        case drafts
        case review
    }

    /// Fields that are missing or unreadable keep their defaults, so a file from an older or
    /// newer build still restores what it can.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        func value<T: Decodable>(_ key: CodingKeys, _ fallback: T) -> T {
            (try? c.decodeIfPresent(T.self, forKey: key)) ?? fallback
        }
        let d = WindowState()
        panes = value(.panes, d.panes)
        sidebarWidth = value(.sidebarWidth, d.sidebarWidth)
        inspectorWidth = value(.inspectorWidth, d.inspectorWidth)
        inspectorTab = value(.inspectorTab, d.inspectorTab)
        inspectorTabs = value(.inspectorTabs, d.inspectorTabs)
        inspectorAutoOpenDone = value(.inspectorAutoOpenDone, d.inspectorAutoOpenDone)
        route = value(.route, d.route)
        selection = value(.selection, d.selection)
        recent = value(.recent, d.recent)
        views = value(.views, d.views)
        drafts = value(.drafts, d.drafts)
        review = value(.review, d.review)
    }
}

// MARK: - The model

/// The window's layout as the shell uses it: which panes are open, their widths, the
/// inspector's tab, each session's view and draft, the selection and the route, kept in
/// `UserDefaults`. One per window.
@MainActor @Observable public final class WindowModel {
    /// The defaults key; the app's store puts it under `low.`.
    public static let key = "window"

    public private(set) var panes: Panes
    /// The window's content width, as the shell last measured it.
    public private(set) var width = PaneRule.windowDefaultWidth
    public private(set) var inspectorTab: InspectorTab
    public private(set) var inspectorTabs: [String: InspectorTab]
    /// A region the keys asked to focus (F6); the serial changes with every request.
    public private(set) var focusRequest: (pane: Pane, serial: Int)?
    /// The width the window should grow to (the inspector opened in a narrow window).
    public private(set) var growRequest: (width: Double, serial: Int)?
    /// The Review tab's view prefs (the view menu's W and trim, review mode's layout).
    public private(set) var review: ReviewPrefs

    /// What the shell measured; read once, for the panes' first width.
    @ObservationIgnored public private(set) var sidebarWidth: Double
    @ObservationIgnored public private(set) var inspectorWidth: Double
    @ObservationIgnored public private(set) var savedSelection: OpenRef?
    @ObservationIgnored public private(set) var savedRoute: String
    @ObservationIgnored public private(set) var recent: [OpenRef]
    @ObservationIgnored private var views: [String: ViewMode]
    @ObservationIgnored private var drafts: [String: String]
    @ObservationIgnored private var autoOpenDone: Bool
    @ObservationIgnored private var serial = 0
    @ObservationIgnored private var pendingSave: Task<Void, Never>?
    @ObservationIgnored private let defaults: any Defaults

    /// - Parameter width: the window's content width before its first frame, when known: the
    ///   pane rule of 4.5 then holds from the first frame, so a window that opens narrow
    ///   shows one pane (design pass, bug 3). Without it the panes follow `resized(to:)`.
    public init(defaults: any Defaults, width: Double? = nil) {
        self.defaults = defaults
        let s = defaults.value(WindowState.self, forKey: WindowModel.key) ?? WindowState()
        panes = s.panes
        review = s.review
        sidebarWidth = min(max(s.sidebarWidth, PaneRule.sidebarMin), PaneRule.sidebarMax)
        inspectorWidth = min(max(s.inspectorWidth, PaneRule.inspectorMin), PaneRule.inspectorMax)
        inspectorTab = s.inspectorTab
        inspectorTabs = s.inspectorTabs
        autoOpenDone = s.inspectorAutoOpenDone
        savedRoute = s.route
        savedSelection = s.selection
        recent = s.recent
        views = s.views
        drafts = s.drafts
        if let width, width > 0 {
            self.width = width
            panes.resize(to: width)
        }
    }

    /// Everything as it would be saved now.
    public var state: WindowState {
        var s = WindowState()
        s.panes = panes
        s.sidebarWidth = sidebarWidth
        s.inspectorWidth = inspectorWidth
        s.inspectorTab = inspectorTab
        s.inspectorTabs = inspectorTabs
        s.inspectorAutoOpenDone = autoOpenDone
        s.route = savedRoute
        s.selection = savedSelection
        s.recent = recent
        s.views = views
        s.drafts = drafts
        s.review = review
        return s
    }

    /// Write the state now.
    public func save() {
        pendingSave?.cancel()
        pendingSave = nil
        defaults.setValue(state, forKey: WindowModel.key)
    }

    /// Write the state within a second, once (for widths that change while a pane is
    /// dragged).
    private func saveSoon() {
        guard pendingSave == nil else { return }
        pendingSave = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            self?.save()
        }
    }

    // MARK: Panes

    public var arrangement: PaneArrangement { panes.arrangement(at: width) }
    public var sidebarOpen: Bool { arrangement.sidebar != .hidden }
    public var inspectorOpen: Bool { arrangement.inspector != .hidden }
    public var widthClass: WidthClass { PaneRule.widthClass(width) }

    /// The window's content width changed.
    public func resized(to width: Double) {
        guard width > 0, width != self.width else { return }
        self.width = width
        var next = panes
        next.resize(to: width)
        if next != panes {
            panes = next
            save()
        }
    }

    public func setSidebar(_ open: Bool) {
        guard open != sidebarOpen else { return }
        panes.setSidebar(open, at: width)
        save()
    }

    public func setInspector(_ open: Bool) {
        guard open != inspectorOpen else { return }
        if let grow = panes.setInspector(open, at: width) {
            serial += 1
            growRequest = (grow, serial)
        }
        // After the user closes it, it never opens by itself (4.4).
        if !open { autoOpenDone = true }
        save()
    }

    /// The Review tab's view prefs changed (W, the view menu, "Unified | Split").
    public func setReview(_ prefs: ReviewPrefs) {
        guard prefs != review else { return }
        review = prefs
        save()
    }

    public func toggleSidebar() { setSidebar(!sidebarOpen) }
    public func toggleInspector() { setInspector(!inspectorOpen) }

    /// The sidebar's or the inspector's width, as the user dragged it.
    public func setSidebarWidth(_ width: Double) {
        guard width >= PaneRule.sidebarMin - 1, abs(width - sidebarWidth) >= 1 else { return }
        sidebarWidth = min(width, PaneRule.sidebarMax)
        saveSoon()
    }

    public func setInspectorWidth(_ width: Double) {
        guard width >= PaneRule.inspectorMin - 1, abs(width - inspectorWidth) >= 1 else { return }
        inspectorWidth = min(width, PaneRule.inspectorMax)
        saveSoon()
    }

    // MARK: The inspector's tab

    /// The tab a session's inspector shows.
    public func tab(for session: SessionID?) -> InspectorTab {
        session.flatMap { inspectorTabs[$0.rawValue] } ?? inspectorTab
    }

    public func setTab(_ tab: InspectorTab, for session: SessionID?) {
        inspectorTab = tab
        if let session { inspectorTabs[session.rawValue] = tab }
        save()
    }

    /// The changes chip and ⇧⌘D (6.1.2): open the inspector on Changes; close it when it is
    /// already there.
    public func toggleChanges(for session: SessionID?) {
        if inspectorOpen && tab(for: session) == .changes {
            setInspector(false)
        } else {
            setTab(.changes, for: session)
            setInspector(true)
        }
    }

    /// The sub-agents chip and ⇧⌘G (ui-spec 6.1.6): open the inspector on Agents; close it
    /// when it is already there, as the changes chip does.
    public func toggleAgents(for session: SessionID?) {
        if inspectorOpen && tab(for: session) == .agents {
            setInspector(false)
        } else {
            setTab(.agents, for: session)
            setInspector(true)
        }
    }

    /// What the session on screen has: the inspector opens by itself once, on Changes or
    /// Plan, the first time a session changes a file or makes a plan (4.4).
    public func noteActivity(session: SessionID, changes: Bool, plan: Bool) {
        guard !autoOpenDone, changes || plan else { return }
        autoOpenDone = true
        if !inspectorOpen {
            setTab(changes ? .changes : .plan, for: session)
            if let grow = panes.setInspector(true, at: width) {
                serial += 1
                growRequest = (grow, serial)
            }
        }
        save()
    }

    // MARK: Focus

    /// F6 and Shift+F6 (7.2): the next or previous open region after `current`.
    public func requestFocus(_ pane: Pane) {
        serial += 1
        focusRequest = (pane, serial)
    }

    // MARK: Sessions

    public func view(for session: SessionID) -> ViewMode {
        views[session.rawValue] ?? .rich
    }

    public func setView(_ mode: ViewMode, for session: SessionID) {
        views[session.rawValue] = mode == .rich ? nil : mode
        save()
    }

    public func draft(for session: SessionID) -> String {
        drafts[session.rawValue] ?? ""
    }

    /// Keep a session's unsent text; an empty one is forgotten.
    public func setDraft(_ text: String, for session: SessionID) {
        let old = drafts[session.rawValue] ?? ""
        guard old != text else { return }
        drafts[session.rawValue] = text.isEmpty ? nil : text
        save()
    }

    /// The selection changed; `nil` clears it. Shown sessions are remembered in order.
    public func setSelection(_ ref: OpenRef?) {
        savedSelection = ref
        if let ref {
            recent.removeAll { $0.id == ref.id }
            recent.append(ref)
            if recent.count > WindowState.recentLimit {
                recent.removeFirst(recent.count - WindowState.recentLimit)
            }
        }
        save()
    }

    /// A session left the sidebar for good (archived, its project removed).
    public func forget(_ session: SessionID) {
        recent.removeAll { $0.id == session }
        if savedSelection?.id == session { savedSelection = nil }
        views[session.rawValue] = nil
        drafts[session.rawValue] = nil
        inspectorTabs[session.rawValue] = nil
        save()
    }

    public func setRoute(_ route: Route) {
        let name = route == .models ? "models" : "workspace"
        guard name != savedRoute, route != .onboarding else { return }
        savedRoute = name
        save()
    }
}
