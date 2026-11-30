import LowModels
import LowProtocol
import SwiftUI

/// The completion popup (5.17): above the box, 6 away, aligned to its left edge, as wide as
/// the column up to 480. The menu's surface (padding 4, radius `r.lg`, fill `overlay`, 1 pt
/// `border`, the `overlay` shadow) and its rows' anatomy (`row` high, side padding 8, 8
/// between parts, radius `r.sm`), with the current item on the `selected` layer. At most
/// eight items show; then the list scrolls. A foot names the keys.
struct CompletionPopup: View {
    let completion: ComposerCompletion
    let select: (Int) -> Void
    let accept: (ComposerCompletionItem) -> Void
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if completion.items.isEmpty {
                Text(completion.kind.emptyText)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.textDisabled))
                    .padding(.horizontal, Tokens.Space.sp8)
                    .frame(maxWidth: .infinity, minHeight: look.size.row, alignment: .leading)
                    .accessibility(
                        A11yDescriptor(.button, completion.kind.emptyText, state: .disabled))
            } else {
                list
            }
            foot
        }
        .padding(Tokens.Space.sp4)
        .frame(maxWidth: Tokens.Layout.completionMaxW, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
        .floatingSurface(.overlay, corner: Tokens.Radius.lg)
        .accessibilityElement(children: .contain)
    }

    private var list: some View {
        let rows = min(completion.items.count, Tokens.Layout.completionRows)
        return ScrollViewReader { proxy in
            ScrollView(.vertical) {
                VStack(spacing: 0) {
                    ForEach(Array(completion.items.enumerated()), id: \.element.id) { i, item in
                        CompletionRow(
                            item: item, isCurrent: i == completion.selected,
                            onHover: { if $0 { select(i) } }, action: { accept(item) }
                        )
                        .id(i)
                    }
                }
            }
            .scrollIndicators(completion.items.count > rows ? .automatic : .never)
            .frame(height: look.size.row * CGFloat(rows))
            .onChange(of: completion.selected) { _, i in proxy.scrollTo(i) }
        }
    }

    /// "arrows move · Enter or Tab inserts · Esc closes", with keycaps, 24 high under a
    /// `border_subtle` line.
    private var foot: some View {
        HStack(spacing: Tokens.Space.sp4) {
            Keycap(.chord(KeyChord(.up)))
            Keycap(.chord(KeyChord(.down)))
            Text("move ·")
            Keycap(.chord(KeyChord(.enter)))
            Text("or")
            Keycap(.chord(KeyChord(.tab)))
            Text("inserts ·")
            Keycap(.chord(KeyChord(.escape)))
            Text("closes")
        }
        .lowFont(.micro)
        .foregroundStyle(look.color(.textMuted))
        .lineLimit(1)
        .padding(.horizontal, Tokens.Space.sp8)
        .frame(
            maxWidth: .infinity, minHeight: look.scaled(24), maxHeight: look.scaled(24),
            alignment: .leading
        )
        .overlay(alignment: .top) {
            Rectangle().fill(look.color(.borderSubtle)).frame(height: Tokens.Stroke.hairline)
        }
        .padding(.top, Tokens.Space.sp4)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("Arrows move, Enter or Tab inserts, Esc closes"))
    }
}

/// One item of the popup. Commands: the name in `code_small` at weight 500, its arguments
/// in `code_small` `text_muted`, the description in `small` `text_muted` at the right.
/// Files: the `file` or `folder` icon 14 and the path in `code_small`, folders in
/// `text_muted`, cut in the middle.
struct CompletionRow: View {
    let item: ComposerCompletionItem
    let isCurrent: Bool
    let onHover: (Bool) -> Void
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            HStack(spacing: Tokens.Space.sp8) {
                switch item.content {
                case .command(let command):
                    Text(command.name).lowFont(.codeSmall, weight: .medium)
                        .foregroundStyle(look.color(.text))
                    if !command.args.isEmpty {
                        Text(command.args).lowFont(.codeSmall)
                            .foregroundStyle(look.color(.textMuted))
                    }
                    Spacer(minLength: Tokens.Space.sp8)
                    Text(command.about).lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                case .file(let file):
                    LowIcon(file.dir ? .folder : .file, size: .small)
                        .foregroundStyle(look.color(.textMuted))
                    path(file.path)
                    Spacer(minLength: 0)
                case .ref(let ref):
                    // "#6 Fix the flaky parser test", "#6.3 bash cargo test -p parser".
                    LowIcon(ref.kind == .turn ? .chat : .terminal, size: .small)
                        .foregroundStyle(look.color(.textMuted))
                    Text(ref.handle).lowFont(.codeSmall, weight: .medium)
                        .foregroundStyle(look.color(.text))
                    Text(ref.title).lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .truncationMode(.tail)
                    Spacer(minLength: 0)
                }
            }
            .lineLimit(1)
            .padding(.horizontal, Tokens.Space.sp8)
            .frame(height: look.size.row)
            .background {
                if isCurrent {
                    RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                        .fill(look.layer(.selected))
                }
            }
            .contentShape(Rectangle())
        }
        .pressReporting()
        .focusEffectDisabled()
        .onHover(perform: onHover)
        .help(helpText)
        .accessibility(
            A11yDescriptor(.button, title, value: detail, state: isCurrent ? .selected : []))
    }

    /// A path with its folders in `text_muted` and its name in `text`, cut in the middle.
    private func path(_ path: String) -> some View {
        let trimmed = path.hasSuffix("/") ? String(path.dropLast()) : path
        let parts = FileRow.split(trimmed)
        let name = parts.name + (path.hasSuffix("/") ? "/" : "")
        return
            (Text(parts.folders).foregroundStyle(look.color(.textMuted))
            + Text(name).foregroundStyle(look.color(.text)))
            .lowFont(.codeSmall)
            .truncationMode(.middle)
    }

    private var title: String {
        switch item.content {
        case .command(let c): c.name
        case .file(let f): f.path
        case .ref(let r): r.handle
        }
    }

    private var detail: String {
        switch item.content {
        case .command(let c): [c.args, c.about].filter { !$0.isEmpty }.joined(separator: ", ")
        case .file(let f): f.dir ? "folder" : "file"
        case .ref(let r): r.title
        }
    }

    private var helpText: String {
        switch item.content {
        case .command(let c): c.about
        case .file(let f): f.path
        case .ref(let r): r.handle + " " + r.title
        }
    }
}
