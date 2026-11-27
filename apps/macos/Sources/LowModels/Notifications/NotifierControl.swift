import Foundation
import LowProtocol

/// What the system notifier can do beyond `Notifier`: take a note back, play a sound or
/// not, and tell the app about clicks and about LOW coming to the front or leaving it. The
/// app's notifier (LowApp/Notifier.swift) has it, and so does the tests' fake; the
/// `NotificationPolicy` finds it on `env.notifier` and connects itself when it is created.
@MainActor public protocol NotifierControl: AnyObject {
    /// Take back a posted note: its session was viewed or closed.
    func withdraw(_ id: String)
    /// Play the system's sound with each note (`[app.notify] sound`).
    var playsSound: Bool { get set }
    /// LOW is the front application now.
    var isFrontmost: Bool { get }
    /// The user clicked a note about this session.
    var onOpen: (@MainActor (SessionID) -> Void)? { get set }
    /// LOW came to the front (true) or left it (false).
    var onFrontmost: (@MainActor (Bool) -> Void)? { get set }
    /// The system's answer when LOW asked to notify, the first time a note was sent: false
    /// when notifications are turned off for LOW in the system's settings.
    var onPermission: (@MainActor (Bool) -> Void)? { get set }
}

/// The notify settings (6.4 General, `[app.notify]`).
public struct NotifyPrefs: Hashable, Sendable {
    /// A session finished.
    public var finished = true
    /// A session needs approval or asked a question.
    public var needsUser = true
    /// A session failed.
    public var failed = true
    /// A download finished or failed.
    public var downloads = true
    /// "Only when LOW is in the background": in front, a toast instead.
    public var backgroundOnly = true
    /// "Play a sound".
    public var sound = false

    public init(
        finished: Bool = true, needsUser: Bool = true, failed: Bool = true,
        downloads: Bool = true, backgroundOnly: Bool = true, sound: Bool = false
    ) {
        self.finished = finished
        self.needsUser = needsUser
        self.failed = failed
        self.downloads = downloads
        self.backgroundOnly = backgroundOnly
        self.sound = sound
    }

    /// The `app.notify` keys of `settings.get`, each at its default when it is missing.
    public init(_ settings: Settings) {
        func flag(_ key: String, _ fallback: Bool) -> Bool {
            if case .bool(let value) = settings.value("app.notify." + key) { return value }
            return fallback
        }
        let d = NotifyPrefs()
        self.init(
            finished: flag("finished", d.finished), needsUser: flag("needs_user", d.needsUser),
            failed: flag("failed", d.failed), downloads: flag("downloads", d.downloads),
            backgroundOnly: flag("background_only", d.backgroundOnly),
            sound: flag("sound", d.sound))
    }
}
