import LowClient
import LowModels
import LowProtocol
import LowUI
import SwiftUI

/// The app's scenes: one main window and Settings. `main.swift` starts it. (Package S2 adds
/// the menus and commands from `Hello.keymap`, the app delegate and window state.)
struct LowApp: App {
    @State private var model: AppModel
    private let selfTest: SelfTest?

    init() {
        let options = Launch.options
        let model = AppModel(client: makeClient(options), env: .live())
        _model = State(initialValue: model)
        selfTest = options.selfTest ? SelfTest(model: model, options: options) : nil
    }

    var body: some Scene {
        Window("LOW", id: "main") {
            RootView(model: model)
                .frame(minWidth: 720, minHeight: 480)
                .onAppear { selfTest?.windowAppeared() }
                .task {
                    await model.start()
                    if let selfTest {
                        await selfTest.run()
                    } else if Launch.options.demo {
                        await model.selectFirstSession()
                    }
                }
        }
        .defaultSize(width: 1100, height: 720)

        Settings {
            SettingsView(model: model.settings)
        }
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
