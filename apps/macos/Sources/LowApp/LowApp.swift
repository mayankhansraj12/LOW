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
    /// The launch animation (ui-spec 6.14), over the window from its first frame.
    @State private var launch: LaunchStage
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
        // The first terminal view may play the terminal's launch (the host decides).
        model.terminalIntro = !(options.demo || options.selfTest)
        // Decided before the host answers, from `[app] intro` as the app last read it and
        // the minor version it last played, both kept in the defaults; the self-test starts
        // it in its `launch` case.
        let version =
            Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
            ?? "0.0"
        let defaults = env.defaults
        let launch = LaunchStage()
        if LaunchIntro.isDue(
            setting: defaults.value(String.self, forKey: LaunchKeys.setting),
            seen: defaults.value(String.self, forKey: LaunchKeys.seen), version: version,
            lowMemory: false, selfTest: options.selfTest || options.demo)
        {
            launch.start()
        }
        launch.onPlayed = {
            defaults.setValue(LaunchIntro.minorVersion(version), forKey: LaunchKeys.seen)
        }
        _launch = State(initialValue: launch)
        selfTest = options.selfTest ? SelfTest(model: model, options: options, launch: launch) : nil
        // Full screen yes, window tabs no (9.2).
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    var body: some Scene {
        Window("LOW", id: "main") {
            RootView(model: model)
                .environment(\.transcriptProbe, selfTest?.probe)
                .environment(launch)
                .overlay { LaunchOverlay(stage: launch, look: model.look) }
                // A change of theme cross-fades the window (plan-frontier 1.7 #19).
                .background { ThemeFade(look: model.look) }
                // `low://` links (Info.plist registers the scheme).
                .onOpenURL { model.openLink($0) }
                .onAppear {
                    delegate.model = model
                    selfTest?.windowAppeared()
                }
                .task {
                    await model.start()
                    await rememberLaunchSetting()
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

/// Where the app keeps what decides its next launch animation (`LaunchIntro`).
enum LaunchKeys {
    /// `[app] intro` as config.toml had it at the last start.
    static let setting = "launch.intro"
    /// The minor version the animation last played in, for `once`.
    static let seen = "launch.introSeen"
}

extension LowApp {
    /// `[app] intro` for the next cold launch, which decides before the host answers.
    @MainActor private func rememberLaunchSetting() async {
        guard let config = try? await model.client.settings() else { return }
        model.env.defaults.setValue(
            config.value("app.intro")?.stringValue, forKey: LaunchKeys.setting)
    }
}

/// Quitting while sessions work asks first (7.8): "2 sessions are still working. They stop
/// now and can be resumed later."
///
/// "Restart now" for an update asks the same question first, and then quits without asking
/// again: the host puts the update in place once the app has quit and opens LOW again. The
/// host is not stopped on the way out (`HostConnection.closeGrace` runs only while the app
/// does), so it outlives the app long enough to do that.
@MainActor final class AppDelegate: NSObject, NSApplicationDelegate {
    var model: AppModel? {
        didSet {
            guard let model, model !== oldValue else { return }
            model.settings.update.hooks.confirm = { count in
                AppDelegate.askToQuit(count, button: "Restart")
            }
            model.settings.update.hooks.quit = { [weak self] in
                self?.quittingForUpdate = true
                NSApplication.shared.terminate(nil)
            }
        }
    }
    /// The update asked already: quit without the question.
    private var quittingForUpdate = false

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if quittingForUpdate { return .terminateNow }
        guard let model else { return .terminateNow }
        if model.workingCount > 0 {
            return Self.askToQuit(model.workingCount) ? .terminateNow : .terminateCancel
        }
        if model.runningProcesses > 0 {
            return Self.askToStop(model.runningProcesses) ? .terminateNow : .terminateCancel
        }
        return .terminateNow
    }

    /// "This session has 2 background commands running. Closing it stops them." with
    /// Close and stop and Cancel (plan-windows-shell 2.3). True when the user goes on.
    static func askToStop(_ running: Int) -> Bool {
        let alert = NSAlert()
        alert.messageText = ProcessWordsText.close(running)
        alert.addButton(withTitle: ProcessWordsText.closeAndStop)
        alert.addButton(withTitle: "Cancel")
        return alert.runModal() == .alertFirstButtonReturn
    }

    /// "2 sessions are still working. They stop now and can be resumed later." True when
    /// the user goes on.
    static func askToQuit(_ count: Int, button: String = "Quit") -> Bool {
        let alert = NSAlert()
        alert.messageText = AppModel.stillWorking(count)
        alert.informativeText =
            (count == 1 ? "It stops" : "They stop") + " now and can be resumed later."
        alert.addButton(withTitle: button)
        alert.addButton(withTitle: "Cancel")
        return alert.runModal() == .alertFirstButtonReturn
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
