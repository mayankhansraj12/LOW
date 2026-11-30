import LowModels
import LowProtocol
import SwiftUI

/// The command palette (ui-spec 6.6): the input, the results in groups and the foot, on a
/// modal surface 600 wide and at most 440 high. Up, Down, Page Up and Page Down move; Enter
/// runs the row under the arrow keys; Esc closes; Backspace in an empty input leaves a step.
/// `PaletteOverlay` places it over the window; it draws whatever its model holds.
public struct PaletteView: View {
    @Bindable var model: PaletteModel
    @FocusState private var inputFocused: Bool
    /// The selection's highlight slides between rows on `snappy` (1.7 #14).
    @Namespace private var selection
    @Environment(\.look) private var look

    public init(model: PaletteModel) {
        self.model = model
    }

    /// Role and name (8.3): a dialog, "Command palette".
    public nonisolated static let descriptor = A11yDescriptor(.dialog, A11y.commandPalette)

    /// The palette as assistive technology reads it, with the depth of each element: the
    /// dialog, its search field and its results, a heading per group and its rows.
    @MainActor static func outline(_ model: PaletteModel, keymap: Keymap = Keymap())
        -> [(depth: Int, descriptor: A11yDescriptor)]
    {
        var out: [(Int, A11yDescriptor)] = [
            (0, descriptor), (1, A11yDescriptor(.textField, A11y.search, value: model.query)),
            (1, A11yDescriptor(.list, A11y.results)),
        ]
        for group in model.groups {
            out.append((2, A11yDescriptor(.heading, group.title)))
            for item in group.items {
                out.append(
                    (
                        2,
                        PaletteRow.descriptor(
                            item, isCurrent: item.id == model.currentID, keymap: keymap)
                    ))
            }
        }
        if let empty = model.nothingMatches { out.append((2, A11yDescriptor(.text, empty))) }
        return out
    }

    /// What the input shows while it is empty.
    public static let placeholder = "Search actions, sessions and commands"

    /// The foot's hint at the right.
    public static let tip = "Type > for actions, / for commands"

    /// The height of the input row and of the foot (6.6), at a look's text scale.
    static func inputHeight(_ look: Look) -> CGFloat { look.scaled(48) }
    static func footHeight(_ look: Look) -> CGFloat { look.scaled(28) }
    static func headHeight(_ look: Look) -> CGFloat { look.scaled(24) }

    /// The height of every head and row, with 4 above and below.
    static func contentHeight(_ groups: [PaletteGroup], empty: Bool, look: Look) -> CGFloat {
        let rows = groups.reduce(0) { $0 + $1.items.count } + (empty ? 1 : 0)
        return CGFloat(groups.count) * headHeight(look) + CGFloat(rows) * look.size.paletteRow
            + 2 * Tokens.Space.sp4
    }

    /// The results' height: their content, up to what the palette's 440 leaves for them.
    static func resultsHeight(_ groups: [PaletteGroup], empty: Bool, look: Look) -> CGFloat {
        min(contentHeight(groups, empty: empty, look: look), maxResultsHeight(look))
    }

    static func maxResultsHeight(_ look: Look) -> CGFloat {
        Tokens.Layout.paletteMaxH - inputHeight(look) - footHeight(look) - 2
            * Tokens.Stroke.hairline
    }

    /// The results' height when they scroll (bug 22): the largest whole number of heads and
    /// rows, from the top, that fits in what 440 leaves, so no row is cut by the foot.
    static func fittedHeight(_ groups: [PaletteGroup], empty: Bool, look: Look) -> CGFloat {
        let room = maxResultsHeight(look)
        var heights: [CGFloat] = []
        for group in groups {
            heights.append(headHeight(look))
            heights += group.items.map { _ in look.size.paletteRow }
        }
        if empty { heights.append(look.size.paletteRow) }
        var used = Tokens.Space.sp4
        for h in heights {
            guard used + h <= room else { break }
            used += h
        }
        return used
    }

    /// How far Page Up and Page Down move: the rows that fit in the results.
    static func pageRows(_ look: Look) -> Int {
        max(1, Int(maxResultsHeight(look) / look.size.paletteRow) - 1)
    }

    public var body: some View {
        VStack(spacing: 0) {
            input
            rule
            results
            rule
            foot
        }
        .frame(width: Tokens.Layout.paletteW)
        .floatingSurface(.modal, corner: Tokens.Radius.xl)
        .accessibility(PaletteView.descriptor, grouping: .contain)
        .onAppear { inputFocused = true }
    }

    private var rule: some View {
        Rectangle().fill(look.color(.borderSubtle)).frame(height: Tokens.Stroke.hairline)
    }

    // MARK: - Input

    private var input: some View {
        HStack(spacing: 10) {
            LowIcon(.search).foregroundStyle(look.color(.textMuted))
            if let step = model.step {
                Chip(step.title)
            }
            TextField("", text: $model.query)
                .textFieldStyle(.plain)
                .lowFont(.body)
                .foregroundStyle(look.color(.text))
                .tint(look.color(.accent))
                .focused($inputFocused)
                .focusEffectDisabled()
                .background(alignment: .leading) {
                    if model.query.isEmpty {
                        Text(PaletteView.placeholder)
                            .lowFont(.body)
                            .lineLimit(1)
                            .foregroundStyle(look.color(.textMuted))
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                }
                .onSubmit { model.choose() }
                .onExitCommand { model.close() }
                .onKeyPress(keys: [.upArrow, .downArrow, .pageUp, .pageDown]) { press in
                    switch press.key {
                    case .upArrow: model.moveUp()
                    case .downArrow: model.moveDown()
                    case .pageUp: model.pageUp(PaletteView.pageRows(look))
                    default: model.pageDown(PaletteView.pageRows(look))
                    }
                    return .handled
                }
                .onKeyPress(.delete) { model.back() ? .handled : .ignored }
                .accessibility(A11yDescriptor(.textField, A11y.search, value: model.query))
            Keycap(.chord(KeyChord(.escape)))
        }
        .padding(.horizontal, 14)
        .frame(height: PaletteView.inputHeight(look))
    }

    // MARK: - Results

    private var results: some View {
        let empty = model.nothingMatches
        let height = PaletteView.contentHeight(model.groups, empty: empty != nil, look: look)
        return Group {
            if height <= PaletteView.maxResultsHeight(look) {
                rows(empty)
            } else {
                // Taller than the palette allows: scroll, keeping the current row in view.
                ScrollViewReader { proxy in
                    ScrollView { rows(empty) }
                        .frame(
                            height: PaletteView.fittedHeight(
                                model.groups, empty: empty != nil, look: look)
                        )
                        .onChange(of: model.currentID) { _, id in
                            if let id { proxy.scrollTo(id) }
                        }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.results))
    }

    private func rows(_ empty: String?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(model.groups) { group in
                Text(group.title)
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(.horizontal, 10)
                    .frame(height: PaletteView.headHeight(look))
                    .accessibilityAddTraits(.isHeader)
                ForEach(group.items) { item in
                    PaletteRow(
                        item: item, isCurrent: item.id == model.currentID, selection: selection
                    ) {
                        model.choose(item)
                    }
                    .id(item.id)
                }
            }
            if let empty {
                Text(empty)
                    .lowFont(.ui)
                    .lineLimit(1)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(.horizontal, 10)
                    .frame(height: look.size.paletteRow)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Tokens.Space.sp4)
        .animation(look.spring(.snappy), value: model.currentID)
    }

    // MARK: - Foot

    private var foot: some View {
        HStack(spacing: 14) {
            HStack(spacing: Tokens.Space.sp4) {
                Keycap(.chord(KeyChord(.up)))
                Keycap(.chord(KeyChord(.down)))
                Text("to move")
            }
            HStack(spacing: Tokens.Space.sp4) {
                Keycap(.chord(KeyChord(.enter)))
                Text("to run")
            }
            HStack(spacing: Tokens.Space.sp4) {
                Keycap(.chord(KeyChord(.escape)))
                Text("to close")
            }
            Spacer(minLength: 0)
            Text(PaletteView.tip)
        }
        .lowFont(.micro)
        .foregroundStyle(look.color(.textMuted))
        .lineLimit(1)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: PaletteView.footHeight(look))
        .accessibilityElement(children: .combine)
    }
}

/// A row of the palette (6.6, D2-13): an icon 16 in `text_muted`, or for a session its
/// status glyph; the title in `ui` with the matched letters in `accent` at 600; at the
/// right the meta in `small` `text_muted` (a session's project and state, a setting's
/// section), then the action's shortcut or its command in `code_small`. The row under the arrow keys has the
/// `selected` layer and an Enter keycap; the pointer's row the `hover` layer.
struct PaletteRow: View {
    let item: PaletteItem
    let isCurrent: Bool
    /// Where the selection's highlight slides; none in a row drawn alone.
    var selection: Namespace.ID?
    let action: () -> Void
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    /// Role, name and value: a button named by its title, its subtitle the value, selected
    /// while it is under the arrow keys, with the action's chord as its shortcut.
    static func descriptor(_ item: PaletteItem, isCurrent: Bool, keymap: Keymap = Keymap())
        -> A11yDescriptor
    {
        var value = item.subtitle ?? ""
        if let status = item.status {
            value = [value, StatusKind(status).word].filter { !$0.isEmpty }.joined(separator: ", ")
        }
        var state: A11yState = isCurrent ? .selected : []
        if item.isCurrent { state.insert(.checked) }
        let shortcut = item.shortcut.flatMap(KeyAction.init(rawValue:)).map {
            keymap.chord($0).display
        }
        return A11yDescriptor(.button, item.title, value: value, state: state, shortcut: shortcut)
    }

    /// The subtitle as drawn: a session's project and its state's word ("dotfiles ·
    /// finished").
    static func subtitle(_ item: PaletteItem) -> String? {
        guard let status = item.status else { return item.subtitle }
        let word = StatusKind(status).word.lowercased()
        return item.subtitle.map { "\($0) · \(word)" } ?? word
    }

    /// The title with its matched letters in `accent` at weight 600.
    static func title(_ item: PaletteItem, look: Look) -> AttributedString {
        var text = AttributedString(item.title)
        let scalars = item.title.unicodeScalars
        for position in item.matched where position < scalars.count {
            let start = scalars.index(scalars.startIndex, offsetBy: position)
            guard let range = Range(start..<scalars.index(after: start), in: text) else { continue }
            text[range].foregroundColor = look.color(.accent)
            text[range].font = look.font(.ui, weight: .semibold)
        }
        return text
    }

    var body: some View {
        Button(action: action) {
            Interactive(isSelected: isCurrent) { state in content(state) }
        }
        .pressReporting()
        .focusEffectDisabled()
        .accessibility(PaletteRow.descriptor(item, isCurrent: isCurrent, keymap: keymap))
    }

    private func content(_ state: ControlState) -> some View {
        HStack(spacing: 10) {
            if let status = item.status {
                // A session: its state's glyph, where the others have their icon.
                StatusGlyph(StatusKind(status)).frame(width: look.scaled(16))
            } else if let icon = Icon(rawValue: item.icon) {
                LowIcon(icon).foregroundStyle(look.color(.textMuted))
            }
            Text(PaletteRow.title(item, look: look))
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .layoutPriority(1)
            Spacer(minLength: Tokens.Space.sp8)
            if let subtitle = PaletteRow.subtitle(item) {
                Text(subtitle)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .truncationMode(.head)
            }
            HStack(spacing: Tokens.Space.sp4) {
                if item.isCurrent {
                    LowGlyph(.check).foregroundStyle(look.color(.accent))
                }
                if let command = item.command {
                    Text(command).lowFont(.codeSmall).foregroundStyle(look.color(.textMuted))
                } else if let action = item.shortcut.flatMap(KeyAction.init(rawValue:)) {
                    Keycap(action)
                }
                if isCurrent {
                    Keycap(.chord(KeyChord(.enter)))
                }
            }
        }
        .lineLimit(1)
        .padding(.horizontal, 10)
        .frame(height: look.size.paletteRow)
        .background {
            let shape = RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
            if isCurrent {
                ZStack {
                    shape.fill(look.layer(.selected))
                    if look.palette.highContrast {
                        shape.strokeBorder(look.color(.border), lineWidth: Tokens.Stroke.hairline)
                    }
                }
                .modifier(SelectionSlide(namespace: selection))
            } else if state.isHovered {
                shape.fill(look.layer(.hover))
            }
        }
        .contentShape(Rectangle())
    }
}

/// The selection's highlight, one shape that slides from row to row.
private struct SelectionSlide: ViewModifier {
    let namespace: Namespace.ID?

    func body(content: Content) -> some View {
        if let namespace {
            content.matchedGeometryEffect(id: "selection", in: namespace)
        } else {
            content
        }
    }
}
