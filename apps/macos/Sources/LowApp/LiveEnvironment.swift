import AppKit
import Foundation
import LowModels
import LowProtocol
import UniformTypeIdentifiers

// The real side effects behind `AppEnvironment`; the notifier is in Notifier.swift.

extension AppEnvironment {
    @MainActor static func live() -> AppEnvironment {
        AppEnvironment(
            notifier: SystemNotifier(), clipboard: SystemClipboard(),
            folders: PanelFolderPicker(), urls: WorkspaceOpener(), defaults: UserDefaultsStore(),
            clock: SystemClock(), info: HostInfo())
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

    func canOpen(_ url: URL) -> Bool {
        let workspace = NSWorkspace.shared
        let values = try? url.resourceValues(forKeys: [.isDirectoryKey, .contentTypeKey])
        // A folder opens in Finder; a package (an app, a bundle) is shown, not launched.
        if values?.isDirectory == true { return !workspace.isFilePackage(atPath: url.path) }
        if let type = values?.contentType,
            type.conforms(to: .executable) || type.conforms(to: .application)
        {
            return false
        }
        guard let app = workspace.urlForApplication(toOpen: url) else { return false }
        // Terminal runs what it opens (`.command`, `.tool`).
        return Bundle(url: app)?.bundleIdentifier != "com.apple.Terminal"
    }

    func openFile(_ url: URL) {
        NSWorkspace.shared.open(url, configuration: NSWorkspace.OpenConfiguration()) {
            _, error in
            guard error != nil else { return }
            Task { @MainActor in NSWorkspace.shared.activateFileViewerSelecting([url]) }
        }
    }

    func reveal(_ url: URL) {
        NSWorkspace.shared.activateFileViewerSelecting([url])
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
