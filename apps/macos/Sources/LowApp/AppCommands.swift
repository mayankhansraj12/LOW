import AppKit
import LowModels
import LowUI
import SwiftUI

/// The menu bar (ui-spec 9.2), drawn from `AppMenu`: LOW (About, Settings…, Quit), File,
/// Edit (the system's), View, Session, Window (the system's) and Help. Every global key of
/// 7.1 is an item here, with the chord the user bound, so it works wherever focus is.
struct AppCommands: Commands {
    let model: AppModel
    @Environment(\.openSettings) private var openSettings

    var body: some Commands {
        CommandGroup(replacing: .appSettings) {
            items(AppMenu.item(.settings).map { [$0] } ?? [])
        }
        CommandGroup(replacing: .appTermination) {
            items(AppMenu.item(.quit).map { [$0] } ?? [])
        }
        CommandGroup(replacing: .newItem) {
            groups(.file)
        }
        // The View menu: LOW's items in place of the system's sidebar and toolbar items.
        CommandGroup(replacing: .sidebar) {
            groups(.view)
        }
        CommandGroup(replacing: .toolbar) {}
        CommandMenu(AppMenuPlace.session.rawValue) {
            groups(.session)
        }
        CommandGroup(replacing: .help) {
            groups(.help)
        }
    }

    @ViewBuilder private func groups(_ place: AppMenuPlace) -> some View {
        let groups = AppMenu.menus.first { $0.place == place }?.groups ?? []
        ForEach(Array(groups.enumerated()), id: \.offset) { index, group in
            if index > 0 { Divider() }
            items(group)
        }
    }

    @ViewBuilder private func items(_ items: [AppMenuItem]) -> some View {
        let keymap = model.keymap
        ForEach(items) { item in
            let chord = item.shortcut(keymap)
            if item.isToggle {
                Toggle(
                    item.title,
                    isOn: Binding(
                        get: { AppMenu.isOn(item.command, model) },
                        set: { _ in run(item.command) })
                )
                .menuShortcut(chord)
                .disabled(!AppMenu.isEnabled(item.command, model))
            } else {
                Button(item.title) { run(item.command) }
                    .menuShortcut(chord)
                    .disabled(!AppMenu.isEnabled(item.command, model))
            }
        }
    }

    private func run(_ command: AppCommand) {
        let openSettings = openSettings
        AppMenu.perform(
            command, on: model, openSettings: { openSettings() },
            quit: { NSApplication.shared.terminate(nil) })
    }
}

extension View {
    /// The item's key equivalent, when it has one.
    @ViewBuilder fileprivate func menuShortcut(_ chord: KeyChord?) -> some View {
        if let chord {
            keyboardShortcut(chord.keyEquivalent, modifiers: chord.eventModifiers)
        } else {
            self
        }
    }
}

/// The second chords of 7.1's global actions (⇧⌘P for the palette, ⌃⇧Tab for the
/// switcher): a menu item takes one key equivalent, so the app catches these before any
/// view does.
@MainActor enum AlternateKeys {
    private static var monitor: Any?

    static func install(_ model: AppModel) {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak model] event in
            guard let model, let chord = KeyChord(event: event),
                let command = AppMenu.alternate(for: chord, keymap: model.keymap)
            else { return event }
            AppMenu.perform(command, on: model)
            return nil
        }
    }
}
