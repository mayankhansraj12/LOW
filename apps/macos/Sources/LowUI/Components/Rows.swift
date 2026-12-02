import LowModels
import SwiftUI

/// How every row is painted (ui-spec 5.13): radius `r.sm`, the `hover` layer on hover,
/// the `selected` layer when selected; in the high-contrast profile a selected row also
/// has a 1 pt `border` outline inside its edge (3.3).
public enum RowLook {
    public static func appearance(state: ControlState, highContrast: Bool) -> Appearance {
        var layers: [LayerRole] = state.isSelected ? [.selected] : []
        if state.isPressed {
            layers.append(.pressed)
        } else if state.isHovered {
            layers.append(.hover)
        }
        let outline: ColorRole? = state.isSelected && highContrast ? .border : nil
        return Appearance(layers: layers, outline: outline, foreground: .text)
    }
}

extension View {
    /// The paint of a row and its focus ring, drawn inside the row so a scrolling list
    /// never clips it.
    func rowChrome(_ state: ControlState) -> some View {
        modifier(RowChrome(state: state))
    }
}

private struct RowChrome: ViewModifier {
    let state: ControlState
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content
            .background {
                AppearanceBackground(
                    appearance: RowLook.appearance(
                        state: state, highContrast: look.palette.highContrast),
                    corner: Tokens.Radius.sm
                )
                .animation(look.animation(.fast), value: state)
            }
            .focusRing(state.isFocused, corner: Tokens.Radius.sm, inside: true)
    }
}

// MARK: - Session row

/// A session in the sidebar (5.13): `session_row` high (48 [28]), padding 6 8 6 6. The
/// state's glyph in a 16 column, 8, the title in `ui` with the time of last activity 8 to
/// its right in `micro` `text_muted`, and 2 below a second line in `small`, coloured by the
/// state. Selected, the title is `ui_medium` `text_strong`; finished and unread, `ui_strong`.
/// On hover or keyboard focus the time gives way to a small `more` button. In compact
/// density the row is one line and the second line moves to its tooltip.
public struct SessionListRow: View {
    let title: String
    let state: StatusKind
    let line2: String
    let time: String
    let project: String
    let detail: String?
    let isSelected: Bool
    let isUnread: Bool
    let matched: [Int]
    let model: String
    let allowsAll: Bool
    /// Live sub-agents: the marker at the end of the second line (plan-parallel-agents
    /// 4.6), drawn while above 0.
    let agents: Int
    let menu: [MenuEntry]
    let action: () -> Void
    @State private var isHovered = false
    @FocusState private var focus: RowPart?
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    /// - Parameters:
    ///   - line2: the second line as 5.13 words it for the state ("Needs approval · edit
    ///     tests/parser.rs").
    ///   - detail: the host's few words for the state (11.4, D1), for the spoken value.
    ///   - matched: while searching, the title's matched letters (positions of its
    ///     Unicode scalars), drawn in `text_strong` (6.1.1).
    ///   - model: the session's model as rows name it ("bonsai-2.5-27b"), the tooltip's
    ///     last line: rows do not name it on screen (plan-frontier 4.3).
    ///   - agents: its live sub-agents, for the marker and the spoken value.
    ///   - menu: the session's context menu, also behind its `more` button.
    public init(
        title: String, state: StatusKind, line2: String, time: String, project: String,
        detail: String? = nil, isSelected: Bool = false, isUnread: Bool = false,
        matched: [Int] = [], model: String = "", allowsAll: Bool = false, agents: Int = 0,
        menu: [MenuEntry] = [], action: @escaping () -> Void
    ) {
        self.agents = agents
        self.title = title
        self.state = state
        self.line2 = line2
        self.time = time
        self.project = project
        self.detail = detail
        self.isSelected = isSelected
        self.isUnread = isUnread
        self.matched = matched
        self.model = model
        self.allowsAll = allowsAll
        self.menu = menu
        self.action = action
    }

    /// The title's step and colour: `ui` `text`; selected, `ui_medium` `text_strong`;
    /// unread, `ui_strong` `text_strong`.
    public nonisolated static func titleStyle(isSelected: Bool, isUnread: Bool)
        -> (role: TypeRole, color: ColorRole)
    {
        if isUnread { return (.uiStrong, .textStrong) }
        if isSelected { return (.uiMedium, .textStrong) }
        return (.ui, .text)
    }

    /// What a session without a title shows, as the header does (6.1.2: "New session"
    /// until the session has a title).
    public nonisolated static let untitled = "New session"

    /// The tooltip: the title; in compact density the second line under it; the model
    /// last.
    public nonisolated static func tooltip(
        title: String, line2: String, model: String, compact: Bool
    ) -> String {
        var lines = [shownTitle(title)]
        if compact { lines.append(line2) }
        if !model.isEmpty { lines.append(model) }
        return lines.joined(separator: "\n")
    }

    /// The title a row shows and is named by.
    public nonisolated static func shownTitle(_ title: String) -> String {
        title.isEmpty ? untitled : title
    }

    /// Role, name, value and state (8.3): a row named by its title; its value "{state
    /// word}, {detail}, {n sub-agents working}, {project}, {time}"; selected.
    public nonisolated static func descriptor(
        title: String, state: StatusKind, detail: String?, project: String, time: String,
        isSelected: Bool, agents: Int = 0
    ) -> A11yDescriptor {
        let parts = [state.word, detail ?? "", RowText.agents(agents) ?? "", project, time]
            .filter { !$0.isEmpty }
        return A11yDescriptor(
            .row, A11y.session(shownTitle(title)), value: parts.joined(separator: ", "),
            state: isSelected ? .selected : [])
    }

    public var body: some View {
        let compact = look.density == .compact
        // The `more` button shows on hover and on keyboard focus, on the row or on itself.
        let showMore =
            (isHovered || focus != nil || forced.contains(.hover) || forced.contains(.focused))
            && !menu.isEmpty && isEnabled
        ZStack(alignment: compact ? .trailing : .topTrailing) {
            Button(action: action) {
                Interactive(isSelected: isSelected) { state in
                    content(compact: compact, hidesTime: showMore).rowChrome(state)
                }
            }
            .pressReporting()
            .focusEffectDisabled()
            .focused($focus, equals: .row)
            .activatesOnEnter(action)
            .help(
                SessionListRow.tooltip(title: title, line2: line2, model: model, compact: compact)
            )
            .accessibility(
                SessionListRow.descriptor(
                    title: title, state: state, detail: detail, project: project, time: time,
                    isSelected: isSelected, agents: agents))
            if showMore {
                // In the time's place: at the row's right padding, centred on line 1.
                IconButton(.more, name: A11y.moreActions, size: .small, menu: menu)
                    .focused($focus, equals: .action)
                    .padding(.trailing, Tokens.Space.sp8)
                    .padding(
                        .top,
                        compact
                            ? 0
                            : Tokens.Space.sp6 + look.lineHeight(.ui) / 2
                                - IconButton.side(.small, look: look) / 2)
            }
        }
        .onHover { isHovered = $0 }
        .lowContextMenu(menu)
    }

    private func content(compact: Bool, hidesTime: Bool) -> some View {
        let style = SessionListRow.titleStyle(isSelected: isSelected, isUnread: isUnread)
        // Disabled (5.1; 6.1.1: the sessions of a project whose folder is missing): all of
        // it in `text_disabled`.
        func role(_ role: ColorRole) -> ColorRole { isEnabled ? role : .textDisabled }
        return HStack(alignment: .top, spacing: Tokens.Space.sp8) {
            StatusGlyph(state)
                .overlay {
                    // Allow everything: a `warning` ring around the glyph (6.15).
                    if allowsAll {
                        Circle()
                            .strokeBorder(look.color(.warning), lineWidth: Tokens.Stroke.hairline)
                            .frame(width: look.scaled(16), height: look.scaled(16))
                    }
                }
                .lineBox(.ui)
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                    Text(titleText(matchedIn: role(.textStrong)))
                        .lowFont(style.role)
                        .foregroundStyle(look.color(role(style.color)))
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if compact, agents > 0 { marker }
                    Text(time)
                        .lowFont(.micro, tabular: true)
                        .foregroundStyle(look.color(role(.textMuted)))
                        .opacity(hidesTime ? 0 : 1)
                }
                .lineBox(.ui)
                if !compact {
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                        Text(line2)
                            .lowFont(.small)
                            .foregroundStyle(look.color(role(state.lineRole)))
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        if agents > 0 { marker }
                    }
                    .lineBox(.small)
                }
            }
        }
        .padding(.leading, Tokens.Space.sp6)
        .padding(.trailing, Tokens.Space.sp8)
        .frame(height: look.size.sessionRow)
        .overlay(alignment: .leading) {
            // Selected: a 2 pt `accent` rail at the row's left edge (plan-frontier 5.1;
            // egui `SELECTED_RAIL`).
            if isSelected {
                RoundedRectangle(cornerRadius: SessionListRow.rail / 2)
                    .fill(look.color(.accent))
                    .frame(width: SessionListRow.rail)
                    .accessibilityHidden(true)
            }
        }
    }

    /// The width of the selected row's `accent` rail.
    static let rail: CGFloat = 2

    /// The sub-agents marker (plan-parallel-agents 4.6): the `agents` glyph at 12 in
    /// `accent`, 3, the live count in `micro` `text_muted`, tabular. A still picture.
    private var marker: some View {
        HStack(spacing: 3) {
            LowGlyph(.agents).foregroundStyle(look.color(isEnabled ? .accent : .textDisabled))
            Text("\(agents)")
                .lowFont(.micro, tabular: true)
                .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
        }
        .fixedSize()
        .accessibilityHidden(true)
    }
}

extension SessionListRow {
    /// The title, its matched letters in `role`.
    fileprivate func titleText(matchedIn role: ColorRole) -> AttributedString {
        let shown = SessionListRow.shownTitle(title)
        var text = AttributedString(shown)
        let scalars = shown.unicodeScalars
        for position in matched where position >= 0 && position < scalars.count {
            let start = scalars.index(scalars.startIndex, offsetBy: position)
            guard let range = Range(start..<scalars.index(after: start), in: text) else { continue }
            text[range].foregroundColor = look.color(role)
        }
        return text
    }
}

/// The parts of a row that take keyboard focus: the row, and an action that shows on hover
/// and on focus (7.3).
enum RowPart: Hashable {
    case row
    case action
    case secondAction
}

// MARK: - Project row

/// A project heading in the sidebar (5.13): `project_row` high, padding 0 4; the chevron at
/// 12, 4, the folder's name in `small_strong` `text_muted`. Closed, a badge at the right: a
/// warning badge with the sessions that need the user, else a neutral one with the number
/// of sessions. On hover a small `plus` and a small `more` button appear at the right. A
/// project whose folder is missing shows the `alert` icon in `warning` before its name.
/// Enter or Space opens and closes it; Right opens, Left closes.
public struct ProjectListRow: View {
    let name: String
    @Binding var isOpen: Bool
    let sessions: Int
    let needYou: Int
    let isMissing: Bool
    let menu: [MenuEntry]
    let onNewSession: () -> Void
    @State private var isHovered = false
    @FocusState private var focus: RowPart?
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    public init(
        name: String, isOpen: Binding<Bool>, sessions: Int, needYou: Int = 0,
        isMissing: Bool = false, menu: [MenuEntry] = [], onNewSession: @escaping () -> Void
    ) {
        self.name = name
        self._isOpen = isOpen
        self.sessions = sessions
        self.needYou = needYou
        self.isMissing = isMissing
        self.menu = menu
        self.onNewSession = onNewSession
    }

    /// The name of the hover button that starts a session here.
    public nonisolated static func newSessionName(_ project: String) -> String {
        "New session in \(project)"
    }

    /// Role, name, value and state (8.3): an expandable row "{name}, project", its value
    /// "{n} need you" when so.
    public nonisolated static func descriptor(name: String, isOpen: Bool, needYou: Int)
        -> A11yDescriptor
    {
        A11yDescriptor(
            .row, A11y.project(name), value: needYou > 0 ? "\(needYou) need you" : "",
            state: isOpen ? .expanded : .collapsed)
    }

    public var body: some View {
        // The buttons show on hover and on keyboard focus, on the row or on themselves.
        let hovering =
            isEnabled
            && (isHovered || focus != nil || forced.contains(.hover) || forced.contains(.focused))
        ZStack(alignment: .trailing) {
            Button {
                isOpen.toggle()
            } label: {
                Interactive { state in
                    content(hovering: hovering).rowChrome(state)
                }
            }
            .pressReporting()
            .focusEffectDisabled()
            .focused($focus, equals: .row)
            .activatesOnEnter { isOpen.toggle() }
            .onKeyPress(.rightArrow) {
                isOpen = true
                return .handled
            }
            .onKeyPress(.leftArrow) {
                isOpen = false
                return .handled
            }
            .accessibility(ProjectListRow.descriptor(name: name, isOpen: isOpen, needYou: needYou))
            if hovering {
                // Within the row's side padding of 4; targets 4 apart (5.1).
                HStack(spacing: Tokens.Space.sp4) {
                    IconButton(.plus, name: ProjectListRow.newSessionName(name), size: .small) {
                        onNewSession()
                    }
                    .focused($focus, equals: .action)
                    if !menu.isEmpty {
                        IconButton(.more, name: A11y.moreActions, size: .small, menu: menu)
                            .focused($focus, equals: .secondAction)
                    }
                }
                .padding(.trailing, Tokens.Space.sp4)
            }
        }
        .onHover { isHovered = $0 }
        .lowContextMenu(menu)
    }

    private func content(hovering: Bool) -> some View {
        let muted = look.color(isEnabled ? .textMuted : .textDisabled)
        return HStack(spacing: Tokens.Space.sp4) {
            LowIcon(isOpen ? .chevronDown : .chevronRight, size: .mini)
                .foregroundStyle(muted)
            if isMissing {
                LowIcon(.alert, size: .mini)
                    .foregroundStyle(look.color(isEnabled ? .warning : .textDisabled))
            }
            Text(name)
                .lowFont(.smallStrong)
                .foregroundStyle(muted)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !isOpen && !hovering {
                if needYou > 0 {
                    Badge(count: needYou, variant: .warning)
                } else {
                    Badge(count: sessions)
                }
            }
        }
        .padding(.horizontal, Tokens.Space.sp4)
        .frame(height: look.size.projectRow)
    }
}

/// "Show 7 more" under a project's sessions (5.13): `row` high, left padding 30, `small`
/// `text_muted`.
public struct ShowMoreRow: View {
    let count: Int
    let action: () -> Void
    @Environment(\.look) private var look

    public init(count: Int, action: @escaping () -> Void) {
        self.count = count
        self.action = action
    }

    /// The row's words.
    public nonisolated static func label(_ count: Int) -> String {
        "Show \(count) more"
    }

    /// Role and name: a button.
    public nonisolated static func descriptor(_ count: Int) -> A11yDescriptor {
        A11yDescriptor(.button, label(count))
    }

    public var body: some View {
        Button(action: action) {
            Interactive { state in
                Text(ShowMoreRow.label(count))
                    .lowFont(.small)
                    .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, 30)
                    .padding(.trailing, Tokens.Space.sp8)
                    .frame(height: look.size.row)
                    .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(ShowMoreRow.descriptor(count))
    }
}

// MARK: - Navigation row

/// What sits at the right of a navigation row.
public enum NavRowTrailing: Hashable, Sendable {
    case keycap(KeyAction)
    case badge(String, BadgeVariant)
}

/// A navigation row (5.13), in the sidebar's foot and the settings navigation: `row` high,
/// side padding 8, an icon 16, 8, the label in `ui`, all `text_muted`; hovered, `text`;
/// selected, the `selected` layer and `text_strong`. A badge may sit at the right. A
/// keycap is not drawn at rest (5.8): the shortcut is in the row's tooltip.
public struct NavRow: View {
    let label: String
    let icon: Icon
    let isSelected: Bool
    let trailing: NavRowTrailing?
    let action: () -> Void
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    public init(
        _ label: String, icon: Icon, isSelected: Bool = false, trailing: NavRowTrailing? = nil,
        action: @escaping () -> Void
    ) {
        self.label = label
        self.icon = icon
        self.isSelected = isSelected
        self.trailing = trailing
        self.action = action
    }

    /// The colour of the label and icon.
    public static func foreground(state: ControlState) -> ColorRole {
        guard state.isEnabled else { return .textDisabled }
        return state.isSelected ? .textStrong : state.isHovered ? .text : .textMuted
    }

    /// Role, name and state (8.3): a button, selected when its route is open.
    public nonisolated static func descriptor(_ label: String, isSelected: Bool) -> A11yDescriptor {
        A11yDescriptor(.button, label, state: isSelected ? .selected : [])
    }

    public var body: some View {
        Button(action: action) {
            Interactive(isSelected: isSelected) { state in
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(icon)
                    Text(label).lowFont(.ui).lineLimit(1)
                    Spacer(minLength: Tokens.Space.sp8)
                    if case .badge(let text, let variant) = trailing {
                        Badge(text, variant: variant)
                    }
                }
                .foregroundStyle(look.color(NavRow.foreground(state: state)))
                .padding(.horizontal, Tokens.Space.sp8)
                .frame(height: look.size.row)
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help(NavRow.tooltip(label, shortcut: shortcut))
        .accessibility(NavRow.descriptor(label, isSelected: isSelected))
    }

    private var shortcut: KeyChord? {
        if case .keycap(let action) = trailing { return keymap.chord(action) }
        return nil
    }

    /// The tooltip: the label, and the shortcut in brackets when the row has one (5.8).
    public nonisolated static func tooltip(_ label: String, shortcut: KeyChord?) -> String {
        IconButton.tooltip(label, shortcut: shortcut)
    }
}

// MARK: - File row

/// What a session did to a file.
public enum FileChange: Hashable, Sendable {
    case changed
    case created

    /// The kind mark (1.2, 5.13): an outlined 14 pt mark in `text_muted`, "~" changed, "+"
    /// created. The word and the shape carry the meaning, not a colour.
    public var mark: String {
        switch self {
        case .changed: "~"
        case .created: "+"
        }
    }
}

/// A changed file in the inspector (5.13): 32 high, padding 0 8 0 12, 8 between parts: the
/// kind mark, the path in `code_small` (folders `text_muted`, the name `text`, cut in the
/// middle), the line counts in `code_small` at weight 500. On hover a small `undo` button
/// ("Revert this file") appears before the counts; a reviewed file has a `check` glyph in
/// `text_muted` after them.
public struct FileRow: View {
    let path: String
    let change: FileChange
    let added: Int
    let removed: Int
    let isReviewed: Bool
    let isSelected: Bool
    let onRevert: () -> Void
    let action: () -> Void
    @State private var isHovered = false
    @FocusState private var focus: RowPart?
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    public init(
        path: String, change: FileChange, added: Int, removed: Int, isReviewed: Bool = false,
        isSelected: Bool = false, onRevert: @escaping () -> Void, action: @escaping () -> Void
    ) {
        self.path = path
        self.change = change
        self.added = added
        self.removed = removed
        self.isReviewed = isReviewed
        self.isSelected = isSelected
        self.onRevert = onRevert
        self.action = action
    }

    /// The folders and the name of a path: "src/" and "lexer.rs".
    public nonisolated static func split(_ path: String) -> (folders: String, name: String) {
        guard let slash = path.lastIndex(of: "/") else { return ("", path) }
        return (String(path[...slash]), String(path[path.index(after: slash)...]))
    }

    /// The counts as the row shows them: "+18", "−4"; a zero count is left out, unless both
    /// are zero. `quiet` (at rest, and in the trace): `diff_add_quiet` and `diff_del_quiet`;
    /// else the full colours (hovered or selected).
    public nonisolated static func counts(added: Int, removed: Int, quiet: Bool = false)
        -> [(String, ColorRole)]
    {
        var out: [(String, ColorRole)] = []
        if added > 0 || removed == 0 {
            out.append(("+\(added)", quiet ? .diffAddQuiet : .diffAdd))
        }
        if removed > 0 { out.append(("\u{2212}\(removed)", quiet ? .diffDelQuiet : .diffDel)) }
        return out
    }

    /// Role, name, value and state (8.3): a row named by its path; its value "changed (or
    /// created), 18 added, 4 removed, reviewed"; selected.
    public nonisolated static func descriptor(
        path: String, change: FileChange, added: Int, removed: Int, isReviewed: Bool,
        isSelected: Bool
    ) -> A11yDescriptor {
        var parts = [
            change == .changed ? "changed" : "created", "\(added) added", "\(removed) removed",
        ]
        if isReviewed { parts.append("reviewed") }
        return A11yDescriptor(
            .row, A11y.path(path), value: parts.joined(separator: ", "),
            state: isSelected ? .selected : [])
    }

    public var body: some View {
        let hovering = isEnabled && (isHovered || forced.contains(.hover))
        let rowFocused = focus == .row || forced.contains(.focused)
        HStack(spacing: Tokens.Space.sp8) {
            Button(action: action) {
                HStack(spacing: Tokens.Space.sp8) {
                    kindMark
                    pathText.frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(Rectangle())
            }
            .pressReporting()
            .focusEffectDisabled()
            .focused($focus, equals: .row)
            .activatesOnEnter(action)
            // The revert button shows on hover and on keyboard focus (7.3).
            if hovering || focus != nil {
                IconButton(.undo, name: A11y.revertThisFile, size: .small, action: onRevert)
                    .focused($focus, equals: .action)
            }
            HStack(spacing: Tokens.Space.sp6) {
                let quiet = !(hovering || isSelected)
                ForEach(FileRow.counts(added: added, removed: removed, quiet: quiet), id: \.0) {
                    text, role in
                    Text(text).foregroundStyle(look.color(self.role(role)))
                }
            }
            .lowFont(.codeSmall, weight: .medium)
            if isReviewed {
                LowGlyph(.check).foregroundStyle(look.color(role(.textMuted)))
            }
        }
        .padding(.leading, Tokens.Space.sp12)
        .padding(.trailing, Tokens.Space.sp8)
        .frame(height: look.scaled(32))
        .rowChrome(
            ControlState(isHovered: hovering, isFocused: rowFocused, isSelected: isSelected)
        )
        .onHover { isHovered = $0 }
        .help(path)
        .accessibility(
            FileRow.descriptor(
                path: path, change: change, added: added, removed: removed,
                isReviewed: isReviewed, isSelected: isSelected),
            grouping: .contain)
    }

    /// A role, or `text_disabled` while the row is disabled (5.1).
    private func role(_ role: ColorRole) -> ColorRole {
        isEnabled ? role : .textDisabled
    }

    private var kindMark: some View {
        // `micro`, mono, weight 600, in a 14 pt outline.
        let side = look.scaled(14)
        return Text(change.mark)
            .font(.system(size: look.fontSize(.micro), weight: .semibold, design: .monospaced))
            .foregroundStyle(look.color(role(.textMuted)))
            .frame(width: side, height: side)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
                    .strokeBorder(look.color(role(.border)), lineWidth: Tokens.Stroke.hairline)
            )
            .frame(width: look.scaled(16))
    }

    private var pathText: some View {
        let parts = FileRow.split(path)
        return
            (Text(parts.folders).foregroundStyle(look.color(role(.textMuted)))
            + Text(parts.name).foregroundStyle(look.color(role(.text))))
            .lowFont(.codeSmall)
            .lineLimit(1)
            .truncationMode(.middle)
    }
}

// MARK: - Settings row and list row

/// A settings row (5.13), in a card: at least `settings_row` high (40, compact 32; D2-11),
/// padding 8 x 12; at the left a label in `ui_medium` `text` and 2 below it a description
/// in `small` `text_muted`; at the right one control, 16 away.
public struct SettingsRow<Control: View>: View {
    let label: String
    let detail: String?
    let control: Control
    @Environment(\.look) private var look

    public init(_ label: String, detail: String? = nil, @ViewBuilder control: () -> Control) {
        self.label = label
        self.detail = detail
        self.control = control()
    }

    /// Role, name and value: a group named by its label, its description the value, with
    /// its control inside.
    public nonisolated static func descriptor(_ label: String, detail: String?) -> A11yDescriptor {
        A11yDescriptor(.group, label, value: detail ?? "")
    }

    public var body: some View {
        HStack(spacing: Tokens.Space.sp16) {
            SettingsLabel(label: label, detail: detail).accessibilityHidden(true)
            control
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.size.settingsRow)
        .accessibility(SettingsRow.descriptor(label, detail: detail), grouping: .contain)
    }
}

/// A settings row whose control is a toggle: the whole row is one target.
public struct SettingsToggleRow: View {
    let label: String
    let detail: String?
    @Binding var isOn: Bool
    @Environment(\.look) private var look

    public init(_ label: String, detail: String? = nil, isOn: Binding<Bool>) {
        self.label = label
        self.detail = detail
        self._isOn = isOn
    }

    public var body: some View {
        HStack(spacing: Tokens.Space.sp16) {
            SettingsLabel(label: label, detail: detail)
            LowToggle(label, isOn: $isOn, labelHidden: true)
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.size.settingsRow)
        .contentShape(Rectangle())
        .onTapGesture { isOn.toggle() }
        // One target: assistive technology sees one toggle named by the row's label.
        .accessibilityRepresentation {
            Toggle(label, isOn: $isOn).toggleStyle(.switch)
        }
    }
}

private struct SettingsLabel: View {
    let label: String
    let detail: String?
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            Text(label)
                .lowFont(.uiMedium)
                .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
            if let detail {
                Text(detail)
                    .lowFont(.small)
                    .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A list row (5.13), in a card: at least 40 high, padding 6 x 12, 10 between parts. A row
/// with an action is one target (a radio or checkbox at its left changes with it), with the
/// row's hover and selected look.
public struct ListRow<Content: View>: View {
    let isSelected: Bool
    let action: (() -> Void)?
    let content: Content
    @Environment(\.look) private var look

    public init(
        isSelected: Bool = false, action: (() -> Void)? = nil,
        @ViewBuilder content: () -> Content
    ) {
        self.isSelected = isSelected
        self.action = action
        self.content = content()
    }

    public var body: some View {
        if let action {
            Button(action: action) {
                Interactive(isSelected: isSelected) { state in
                    row.contentShape(Rectangle()).rowChrome(state)
                }
            }
            .pressReporting()
            .focusEffectDisabled()
            .activatesOnEnter(action)
        } else {
            row
        }
    }

    private var row: some View {
        HStack(spacing: 10) {
            content
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(maxWidth: .infinity, minHeight: look.scaled(40), alignment: .leading)
    }
}
