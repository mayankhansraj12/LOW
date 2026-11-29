import AppKit
import LowClient
import LowModels
import LowProtocol
import LowUI
import SwiftUI

/// The app's scenes: one main window and Settings, with the menu bar of `AppCommands`.
/// `main.swift` starts it.
struct LowApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var model: AppModel
    /// The launch animation runs (ui-spec 6.14), over the window from its first frame.
    @State private var launching: Bool
    private let selfTest: SelfTest?

    init() {
        let options = Launch.options
        var env = AppEnvironment.live()
        if options.demo || options.selfTest {
            // A recorded or scripted run keeps its window state to itself.
            env.defaults = MemoryDefaults()
        }
        let model = AppModel(client: makeClient(options), env: env)
        if !options.demo {
            // The demo's folders are not on this machine.
            model.sidebar.folderExists = { FileManager.default.fileExists(atPath: $0) }
        }
        _model = State(initialValue: model)
        // Decided before the host answers (MAC keeps `[app] intro` and `once`'s version in
        // the defaults); the self-test starts it in its `launch` case.
        let version =
            Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
            ?? "0.0"
        _launching = State(
            initialValue: LaunchIntro.isDue(
                setting: nil, seen: nil, version: version, lowMemory: false,
                selfTest: options.selfTest || options.demo))
        selfTest = options.selfTest ? SelfTest(model: model, options: options) : nil
        // Full screen yes, window tabs no (9.2).
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    var body: some Scene {
        Window("LOW", id: "main") {
            RootView(model: model)
                .overlay {
                    if launching { LaunchOverlay { launching = false } }
                }
                // `low://` links (Info.plist registers the scheme).
                .onOpenURL { model.openLink($0) }
                .onAppear {
                    delegate.model = model
                    selfTest?.windowAppeared()
                }
                .task {
                    await model.start()
                    // Once, with the lists loaded: a click that started LOW finds its session.
                    model.startNotifications()
                    if let selfTest {
                        await selfTest.run()
                    } else if Launch.options.demo {
                        await model.selectFirstSession()
                    }
                }
        }
        .defaultSize(width: PaneRule.windowDefaultWidth, height: PaneRule.windowDefaultHeight)
        .windowResizability(.contentMinSize)
        .windowToolbarStyle(.unified(showsTitle: false))
        .commands { AppCommands(model: model) }

        Settings {
            // It sets its own look from the settings it shows.
            SettingsRoot(model: model)
                .environment(\.keymap, model.keymap)
        }
    }
}

/// Quitting while sessions work asks first (7.8): "2 sessions are still working. They stop
/// now and can be resumed later."
@MainActor final class AppDelegate: NSObject, NSApplicationDelegate {
    var model: AppModel?

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let model, model.workingCount > 0 else { return .terminateNow }
        let count = model.workingCount
        let alert = NSAlert()
        alert.messageText = AppModel.stillWorking(count)
        alert.informativeText =
            (count == 1 ? "It stops" : "They stop") + " now and can be resumed later."
        alert.addButton(withTitle: "Quit")
        alert.addButton(withTitle: "Cancel")
        return alert.runModal() == .alertFirstButtonReturn ? .terminateNow : .terminateCancel
    }
}

extension AppModel {
    /// The demo opens on the newest session of the first project.
    func selectFirstSession() async {
        guard let project = projects.first, let row = sessionsByProject[project.id]?.first
        else { return }
        await select(row.id)
    }
}
