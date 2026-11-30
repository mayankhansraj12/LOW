import LowModels
import SwiftUI

/// The Review tab's keys (plan-design-pass 1.11), while the diff has focus and no field
/// does: N and P the next and previous hunk, Shift+N, Shift+P, ] and [ the file; Down and
/// Up the line cursor (Shift grows the selection); A keep (Shift+A the file), X revert,
/// C comment, O open; Enter and Space fold the cursor's hunk; W wrapping, F the file
/// list, E review mode, ? the shortcuts. Esc (`escape`) clears the line selection, then
/// leaves review mode.
@MainActor struct ReviewKeys {
    let model: InspectorModel
    let access: ReviewPrefsAccess
    let onFiles: () -> Void
    let onShortcuts: () -> Void

    /// The table of "Keyboard shortcuts" (1.11).
    static let table: [(String, String)] = [
        ("N  P", "Next and previous hunk"),
        ("\u{21e7}N  \u{21e7}P  ]  [", "Next and previous file"),
        ("\u{2193}  \u{2191}", "Move the line cursor"),
        ("\u{21e7}\u{2193}  \u{21e7}\u{2191}", "Extend the line selection"),
        ("A  \u{21e7}A", "Keep the hunk, keep the file"),
        ("X", "Revert the hunk"),
        ("C", "Comment on the selected lines"),
        ("O", "Open the file at the cursor line"),
        ("\u{21a9}  Space", "Fold or open the hunk"),
        ("W", "Wrap long lines on or off"),
        ("F", "Go to the file list"),
        ("E", "Review mode"),
        ("\u{2318}\u{21a9}", "Send the comments"),
        ("Esc", "Close the field, clear the selection, leave review mode"),
    ]

    func handle(_ press: KeyPress) -> KeyPress.Result {
        guard model.composing == nil else { return .ignored }
        let shift = press.modifiers.contains(.shift)
        guard press.modifiers.subtracting([.shift, .capsLock, .numericPad, .function]).isEmpty
        else { return .ignored }
        switch press.key {
        case .downArrow:
            model.moveLine(forward: true, extend: shift)
            return .handled
        case .upArrow:
            model.moveLine(forward: false, extend: shift)
            return .handled
        case .return, .space:
            guard let (path, hunk) = model.focused else { return .ignored }
            model.toggleOpen(path, hunk)
            return .handled
        default: break
        }
        switch press.characters.lowercased() {
        case "n": shift ? model.moveFile(forward: true) : model.moveHunk(forward: true)
        case "p": shift ? model.moveFile(forward: false) : model.moveHunk(forward: false)
        case "]": model.moveFile(forward: true)
        case "[": model.moveFile(forward: false)
        case "a":
            if shift, let path = model.selectedPath {
                model.toggleKeepFile(path)
            } else if let (path, hunk) = model.focused {
                model.toggleKeep(path, hunk)
            } else {
                return .ignored
            }
        case "x":
            guard let (path, hunk) = model.focused else { return .ignored }
            Task { await model.revertHunk(path, hunk) }
        case "c":
            model.commentOnSelection()
        case "o":
            guard let path = model.selectedPath else { return .ignored }
            let line =
                model.lineSelection.flatMap { s in
                    model.files[s.path]?.hunk(key: s.key)?.rows.first { $0.id == s.end }?.new
                } ?? model.focused?.hunk.newStart
            Task { await model.open(path, line: line) }
        case "w": access.toggleWrap()
        case "f": onFiles()
        case "e": model.setReviewMode(!model.reviewMode)
        case "?", "/": onShortcuts()
        default:
            return .ignored
        }
        return .handled
    }

    /// Esc with the diff focused: the line selection goes, else review mode ends.
    func escape() {
        if model.clearLineSelection() { return }
        if model.reviewMode { model.setReviewMode(false) }
    }
}

/// "Keyboard shortcuts" (?): the table of 1.11 in a popover.
struct ReviewShortcuts: View {
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            Text(A11y.keyboardShortcuts)
                .lowFont(.uiStrong)
                .foregroundStyle(look.color(.textStrong))
                .padding(.bottom, Tokens.Space.sp4)
                .accessibilityAddTraits(.isHeader)
            Grid(alignment: .leading, horizontalSpacing: Tokens.Space.sp12, verticalSpacing: 4) {
                ForEach(ReviewKeys.table, id: \.0) { keys, does in
                    GridRow {
                        Text(keys)
                            .lowFont(.small, weight: .medium)
                            .foregroundStyle(look.color(.text))
                        Text(does)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
        .frame(width: 300, alignment: .leading)
    }
}
