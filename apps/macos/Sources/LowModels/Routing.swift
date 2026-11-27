import Foundation

/// Where the main window is. (Package S2 owns this file; S6 and S7 add their steps and tabs.)
public enum Route: Hashable, Sendable {
    /// First run: no config.toml yet.
    case onboarding
    /// Sidebar, session and inspector.
    case workspace
    /// The model manager.
    case models
}
