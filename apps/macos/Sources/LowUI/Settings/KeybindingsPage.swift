import LowModels
import LowProtocol
import SwiftUI

/// Settings › Keybindings (6.4): a search field, then the shortcuts of 7.1 grouped as
/// there, each with a capture field and, when it differs from the default, a small `undo`
/// button; "Reset all…" at the end. A chord already in use shows "Used by {action}" with
/// "Replace".
struct KeybindingsPage: View {
    @Bindable var model: SettingsModel
    @State private var confirmingReset = false

    /// The host has no `[keys]` table and no `keymap.set` yet, so changes last until LOW
    /// quits; this neutral banner says so.
    static let unsavedNote = "Changes to shortcuts last until LOW quits."

    var body: some View {
        let keys = model.keybindings
        Banner(KeybindingsPage.unsavedNote)
        SearchField(
            "Search shortcuts", text: Binding(get: { keys.query }, set: { keys.query = $0 }))
        ForEach(SettingsShortcutGroup.allCases) { group in
            let shortcuts = keys.visible(in: group)
            if !shortcuts.isEmpty || group.note != nil {
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                    SettingsGroupTitle(group.rawValue)
                    if !shortcuts.isEmpty {
                        Card {
                            ForEach(Array(shortcuts.enumerated()), id: \.element.id) {
                                i, shortcut in
                                if i > 0 { CardDivider() }
                                ShortcutRow(model: model, shortcut: shortcut)
                            }
                        }
                    }
                    if let note = group.note { SettingsNote(note) }
                }
            }
        }
        LowButton("Reset all…", variant: .danger) { confirmingReset = true }
            .disabled(keys.changed.isEmpty && keys.conflict == nil)
            .confirmationDialog(
                "Reset all shortcuts?", isPresented: $confirmingReset, titleVisibility: .visible
            ) {
                Button("Reset all", role: .destructive) { keys.resetAll() }
            } message: {
                Text("Every shortcut goes back to its default.")
            }
    }
}

/// A shortcut: the action's name, its chord in a capture field, and "Reset" when it differs
/// from the default. A family of chords (⌘1 … ⌘9) is shown as it is.
private struct ShortcutRow: View {
    let model: SettingsModel
    let shortcut: SettingsShortcut
    @Environment(\.look) private var look

    var body: some View {
        let keys = model.keybindings
        let id = "shortcut.\(shortcut.action)"
        HStack(spacing: Tokens.Space.sp8) {
            Text(shortcut.title)
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .frame(maxWidth: .infinity, alignment: .leading)
            if keys.isChanged(shortcut.action) {
                IconButton(.undo, name: "Reset", size: .small) { keys.reset(shortcut.action) }
            }
            if shortcut.isFamily {
                family
            } else {
                ShortcutField(
                    shortcut.title, chord: chord, conflict: keys.conflictTitle(shortcut.action)
                ) {
                    keys.replace()
                }
            }
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .settingsHighlight(model.isHighlighted(id))
        .id(id)
    }

    /// The field's chord: the one waiting in conflict, else the one in effect.
    private var chord: Binding<KeyChord?> {
        let keys = model.keybindings
        let action = shortcut.action
        return Binding(
            get: { keys.shown(action).flatMap { KeyChord(wire: $0) } },
            set: { keys.capture(action, chord: $0?.wire) })
    }

    /// "⌘1 … ⌘9": the first and last chords of the family.
    private var family: some View {
        let chords = model.keybindings.chords(shortcut.action).all.compactMap {
            KeyChord(wire: $0)
        }
        return HStack(spacing: Tokens.Space.sp4) {
            if let first = chords.first { Keycap(.chord(first)) }
            if chords.count > 1, let last = chords.last {
                Text("…").lowFont(.small).foregroundStyle(look.color(.textMuted))
                Keycap(.chord(last))
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(shortcut.title))
    }
}
