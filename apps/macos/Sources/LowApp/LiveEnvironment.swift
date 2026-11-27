import AppKit
import Foundation
import LowModels
import LowProtocol

// The real side effects behind `AppEnvironment`. (Package S9 replaces `SilentNotifier`
// with the UNUserNotificationCenter notifier in Notifier.swift.)

extension AppEnvironment {
    @MainActor static func live() -> AppEnvironment {
        AppEnvironment(
            notifier: SystemNotifier(), clipboard: SystemClipboard(),
            folders: PanelFolderPicker(), urls: WorkspaceOpener(), defaults: UserDefaultsStore(),
            clock: SystemClock(), info: HostInfo())
    }
}

/// Posts nothing yet; sets the Dock badge.
@MainActor final class SilentNotifier: Notifier {
    func post(_ note: UserNote) {}

    func setBadge(_ count: Int) {
        NSApplication.shared.dockTile.badgeLabel = count > 0 ? String(count) : nil
    }
}

@MainActor final class SystemClipboard: Clipboard {
    func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    func text() -> String? {
        NSPasteboard.general.string(forType: .string)
    }
}

@MainActor final class PanelFolderPicker: FolderPicker {
    func pickFolder(prompt: String) async -> URL? {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = prompt
        return await panel.begin() == .OK ? panel.url : nil
    }
}

@MainActor final class WorkspaceOpener: URLOpener {
    func open(_ url: URL) {
        NSWorkspace.shared.open(url)
    }
}

/// `UserDefaults.standard`, with every key under `low.`.
@MainActor final class UserDefaultsStore: Defaults {
    func data(forKey key: String) -> Data? {
        UserDefaults.standard.data(forKey: "low." + key)
    }

    func set(_ data: Data?, forKey key: String) {
        UserDefaults.standard.set(data, forKey: "low." + key)
    }
}
