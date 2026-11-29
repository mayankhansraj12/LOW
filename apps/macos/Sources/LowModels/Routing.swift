import Foundation
import LowProtocol

/// Where the main window is (ui-spec 4.2). The onboarding step and the model manager's view
/// are kept by their own models (`OnboardingModel.step`, the model manager's tab); Settings
/// is its own window on macOS. Changing route never stops, detaches or reloads a session.
public enum Route: Hashable, Sendable {
    /// First run: no config.toml yet. The whole window, no sidebar.
    case onboarding
    /// Sidebar, header, chat area and inspector.
    case workspace
    /// The model manager: the sidebar stays, the page replaces the rest.
    case models
    /// The Usage screen (6.13): the sidebar stays, the page replaces the rest.
    case usage
}

/// Moving between sessions with the keys of 7.1: the sidebar's order, as it is drawn.
public enum SessionNavigation {
    /// The session `delta` rows away from `current` (⇧⌘[ and ⇧⌘]), stopping at the ends;
    /// with nothing selected, the first row (or the last, going up).
    public static func step(_ order: [SessionID], from current: SessionID?, by delta: Int)
        -> SessionID?
    {
        guard !order.isEmpty else { return nil }
        guard let current, let here = order.firstIndex(of: current) else {
            return delta < 0 ? order.last : order.first
        }
        let target = min(max(here + delta, 0), order.count - 1)
        return target == here ? nil : order[target]
    }

    /// The nth row, from 1 (⌘1 to ⌘9).
    public static func nth(_ order: [SessionID], _ n: Int) -> SessionID? {
        n >= 1 && n <= order.count ? order[n - 1] : nil
    }

    /// The next session after `current` that waits for the user, going round (⇧⌘A, 7.8).
    public static func nextWaiting(
        _ order: [(id: SessionID, waits: Bool)], after current: SessionID?
    )
        -> SessionID?
    {
        let start = current.flatMap { c in order.firstIndex { $0.id == c } } ?? -1
        for offset in 1...max(order.count, 1) {
            let i = (start + offset) % max(order.count, 1)
            guard order.indices.contains(i) else { return nil }
            if order[i].waits && order[i].id != current { return order[i].id }
        }
        return nil
    }
}

/// F6 and Shift+F6 (7.2): the regions in order, skipping those that are closed.
public enum PaneCycle {
    public static func next(after current: Pane?, open: [Pane], forward: Bool) -> Pane? {
        let order = Pane.allCases.filter(open.contains)
        guard !order.isEmpty else { return nil }
        guard let current, let here = order.firstIndex(of: current) else {
            return forward ? order.first : order.last
        }
        let step = forward ? 1 : order.count - 1
        return order[(here + step) % order.count]
    }
}

/// The order Shift+Tab and Session › Next Mode go through the permission modes, as the
/// engine's `PermissionMode::next`: ask, accept edits, plan, and auto when allowed. Allow
/// everything is never reached by cycling; cycling leaves it for ask.
public enum ModeCycle {
    public static func next(after mode: PermissionMode, autoAllowed: Bool) -> PermissionMode {
        switch mode {
        case .ask: .acceptEdits
        case .acceptEdits: .plan
        case .plan: autoAllowed ? .auto : .ask
        case .auto, .allowAll, .unknown: .ask
        }
    }
}
