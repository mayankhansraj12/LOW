import AppKit
import Foundation
import LowModels
import LowProtocol
import UserNotifications

/// The notifier behind `AppEnvironment.live()` (ui-spec 6.7): notes through the system's
/// notification center, the count of sessions that need the user on the Dock icon, and a
/// click that brings LOW to the front and opens the session. LOW asks for permission the
/// first time it would send a note, not at launch. Notes carry no buttons, so nothing is
/// approved unseen, and make no sound unless the setting says so.
///
/// The notification center works only in an app bundle: run as a bare executable
/// (`swift run LowApp`) or for `--self-test`, LOW sets the badge and posts nothing.
@MainActor final class SystemNotifier: NSObject, Notifier, NotifierControl {
    var playsSound = false
    var onOpen: (@MainActor (SessionID) -> Void)?
    var onFrontmost: (@MainActor (Bool) -> Void)?
    var onPermission: (@MainActor (Bool) -> Void)?

    var isFrontmost: Bool { NSApplication.shared.isActive }

    private enum Permission {
        case unknown
        case asking
        case granted
        case refused
    }

    private let center: UNUserNotificationCenter?
    private var permission = Permission.unknown
    /// Notes sent while LOW asks for permission.
    private var waiting: [UNNotificationRequest] = []
    private var observers: [NSObjectProtocol] = []

    override init() {
        center = SystemNotifier.hasCenter ? UNUserNotificationCenter.current() : nil
        super.init()
        // Set at once, so the click that started LOW still arrives.
        center?.delegate = self
        let notifications = NotificationCenter.default
        for (name, front) in [
            (NSApplication.didBecomeActiveNotification, true),
            (NSApplication.didResignActiveNotification, false),
        ] {
            observers.append(
                notifications.addObserver(forName: name, object: nil, queue: .main) {
                    [weak self] _ in
                    MainActor.assumeIsolated { self?.onFrontmost?(front) }
                })
        }
    }

    /// The notification center needs an app bundle with an identifier, and the self-test
    /// must never post.
    static var hasCenter: Bool {
        Bundle.main.bundleIdentifier != nil && Bundle.main.bundleURL.pathExtension == "app"
            && !Launch.options.selfTest
    }

    func post(_ note: UserNote) {
        guard let center else { return }
        let content = UNMutableNotificationContent()
        content.title = note.title
        content.body = note.body
        if let session = note.session {
            content.userInfo = ["session": session.rawValue]
            content.threadIdentifier = session.rawValue
        }
        if playsSound { content.sound = .default }
        // The same id replaces the note about the same session.
        let request = UNNotificationRequest(identifier: note.id, content: content, trigger: nil)
        switch permission {
        case .granted: center.add(request)
        case .refused: break
        case .asking: waiting.append(request)
        case .unknown:
            waiting.append(request)
            ask(center)
        }
    }

    func setBadge(_ count: Int) {
        NSApplication.shared.dockTile.badgeLabel = count > 0 ? String(count) : nil
    }

    func withdraw(_ id: String) {
        center?.removeDeliveredNotifications(withIdentifiers: [id])
        center?.removePendingNotificationRequests(withIdentifiers: [id])
    }

    /// Ask once, the first time a note would be sent; then send what waited.
    private func ask(_ center: UNUserNotificationCenter) {
        permission = .asking
        Task {
            let status = await center.notificationSettings().authorizationStatus
            let allowed: Bool
            switch status {
            case .authorized, .provisional:
                allowed = true
            case .notDetermined:
                allowed =
                    (try? await center.requestAuthorization(options: [.alert, .sound])) ?? false
            default:
                allowed = false
            }
            permission = allowed ? .granted : .refused
            onPermission?(allowed)
            let notes = waiting
            waiting = []
            if allowed {
                for request in notes { try? await center.add(request) }
            }
        }
    }

    /// A note was clicked: LOW to the front, its window shown, the session opened.
    private func opened(_ session: String?) {
        NSApplication.shared.activate()
        if NSApplication.shared.keyWindow == nil,
            let window = NSApplication.shared.windows.first(where: \.canBecomeMain)
        {
            if window.isMiniaturized { window.deminiaturize(nil) }
            window.makeKeyAndOrderFront(nil)
        }
        if let session { onOpen?(SessionID(session)) }
    }
}

extension SystemNotifier: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        let session = response.notification.request.content.userInfo["session"] as? String
        await MainActor.run { self.opened(session) }
    }

    /// A note posted while LOW is in front ("Only when LOW is in the background" is off) is
    /// shown as a banner too.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        let sound = await MainActor.run { self.playsSound }
        return sound ? [.banner, .list, .sound] : [.banner, .list]
    }
}
