import AppKit
import LowModels
import LowProtocol
import SwiftUI
import UniformTypeIdentifiers

// What the composer holds besides its text: the tray of attached files with their choice
// rows (plan-attachments 7.3, 7.4), the drop target's words (7.5), and the new-session
// state's profile choice above the box (F5-03).

/// The tray (plan-attachments 7.3): the files that go with the message, inside the box
/// above the text. Tiles flow from the left, `sp6` apart, and wrap; two rows show (102
/// [86] high), and with more the tray scrolls inside itself. Left and Right move between
/// tiles, Delete removes one, Esc goes back to the text, Space and Enter preview.
struct ComposerTray: View {
    let model: ComposerModel
    @FocusState private var focus: Int?
    @State private var height: CGFloat = 0
    @Environment(\.look) private var look

    /// Two rows of tiles and the gap between them.
    static func maxHeight(_ look: Look) -> CGFloat {
        look.size.fileTile * CGFloat(Tokens.Limits.trayRows) + Tokens.Space.sp6
    }

    var body: some View {
        ScrollView(.vertical) {
            FlowLayout(spacing: Tokens.Space.sp6, lineSpacing: Tokens.Space.sp6) {
                ForEach(model.files) { file in
                    TrayTile(model: model, file: file, focus: $focus, keys: keys(file.id))
                        .transition(
                            look.reducesMotion
                                ? .opacity
                                : .asymmetric(
                                    insertion: .offset(y: Tokens.Motion.rise)
                                        .combined(with: .opacity),
                                    removal: .opacity))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .onGeometryChange(for: CGFloat.self) {
                $0.size.height
            } action: {
                height = $0
            }
        }
        .scrollIndicators(.automatic)
        .scrollDisabled(height <= ComposerTray.maxHeight(look))
        .frame(height: min(max(height, look.size.fileTile), ComposerTray.maxHeight(look)))
        .animation(look.animation(.base), value: model.files.map(\.id))
        .onChange(of: model.trayFocusRequest) { focus = model.files.first?.id }
        .onChange(of: model.announcement) { _, words in
            if let words { Announce.post(words) }
        }
        .accessibilityElement(children: .contain)
        .accessibility(
            A11yDescriptor(.group, A11y.attachments, value: model.trayValue), grouping: .contain)
    }

    /// The keys of a tile that has focus.
    private func keys(_ id: Int) -> TrayKeys {
        TrayKeys(
            move: { step in
                let ids = model.files.map(\.id)
                guard let i = ids.firstIndex(of: id) else { return }
                focus = ids[min(max(i + step, 0), ids.count - 1)]
            },
            remove: {
                let ids = model.files.map(\.id)
                let i = ids.firstIndex(of: id) ?? 0
                model.removeFile(id)
                let rest = model.files.map(\.id)
                if rest.isEmpty {
                    model.requestFocus()
                } else {
                    focus = rest[min(i, rest.count - 1)]
                }
            },
            leave: {
                focus = nil
                model.requestFocus()
            })
    }
}

/// What the tray does for a tile's keys.
struct TrayKeys {
    let move: (Int) -> Void
    let remove: () -> Void
    let leave: () -> Void
}

/// One file of the tray: the tile with its picture, its menu (secondary click), the pages
/// popover, and its keys.
struct TrayTile: View {
    let model: ComposerModel
    let file: TrayFile
    var focus: FocusState<Int?>.Binding
    let keys: TrayKeys
    @State private var thumb: CGImage?
    @State private var pages: PagesAsk?
    @Environment(\.look) private var look

    /// The tile's state as the component draws it.
    static func state(_ state: TrayFileState) -> FileTileState {
        switch state {
        case .quiet, .ready: .ready
        case .reading(let share): .reading(progress: share)
        case .choice: .choice
        case .refused: .refused
        }
    }

    /// Where its picture comes from: the host's thumbnail, else the file itself.
    var thumbPath: String? { file.staged?.thumb ?? file.origin }

    var body: some View {
        FileTile(
            name: file.name, facts: file.line, kind: file.kind, thumb: thumb,
            state: TrayTile.state(file.state), short: file.plan?.short, tooltip: file.tooltip,
            onOpen: { [model, id = file.id] in Task { await TrayTile.preview(model, from: id) } },
            onRemove: { [model, id = file.id] in model.removeFile(id) }
        )
        .focus(focus, id: file.id)
        .modifier(
            ThumbLoader(path: thumbPath, kind: file.kind, off: model.lowMemory, image: $thumb)
        )
        .onKeyPress(.leftArrow) {
            keys.move(-1)
            return .handled
        }
        .onKeyPress(.rightArrow) {
            keys.move(1)
            return .handled
        }
        .onKeyPress(.delete) {
            keys.remove()
            return .handled
        }
        .onKeyPress(.deleteForward) {
            keys.remove()
            return .handled
        }
        .onKeyPress(.escape) {
            keys.leave()
            return .handled
        }
        .onKeyPress(.space) {
            Task { await TrayTile.preview(model, from: file.id) }
            return .handled
        }
        .lowContextMenu(TrayTile.menu(file, model: model) { pages = $0 })
        .lowPopover(
            isPresented: Binding(get: { pages != nil }, set: { if !$0 { pages = nil } }),
            arrowEdge: .top
        ) {
            if let ask = pages {
                PagesPopover(ask: ask) { range in
                    model.setForm(ask.form, pages: range, for: file.id)
                    pages = nil
                }
            }
        }
    }

    /// Quick Look over the tray's files, from this one (plan 7.11).
    static func preview(_ model: ComposerModel, from id: Int) async {
        let items = await model.previewItems()
        let index = model.files.filter { $0.staged != nil }.firstIndex { $0.id == id } ?? 0
        QuickLook.shared.show(items, at: index)
    }

    /// The tile's menu (plan 7.3): Preview; for a PDF "Send as" and "Choose pages…"; for an
    /// image "Image size"; "Insert as text instead" for a long paste; "Show in the file
    /// manager" while the app knows where it came from; Remove.
    static func menu(
        _ file: TrayFile, model: ComposerModel, askPages: @escaping @MainActor (PagesAsk) -> Void
    ) -> [MenuEntry] {
        let id = file.id
        var out: [MenuEntry] = [
            .item(MenuItem("Preview") { Task { await preview(model, from: id) } })
        ]
        let form = file.send?.form ?? .auto
        let total = file.staged?.facts.pages ?? 1
        if file.kind == .pdf {
            out += [.separator, .head("Send as")]
            for (title, choice) in [
                ("Automatic", FileForm.auto), ("The original", .native), ("Text only", .text),
            ] {
                out.append(
                    .item(
                        MenuItem(title, isCurrent: form == choice, id: "form-\(title)") {
                            model.setForm(choice, for: id)
                        }))
            }
            out.append(
                .item(
                    MenuItem("Pages as images…", isCurrent: form == .pages, id: "form-pages") {
                        askPages(PagesAsk(form: .pages, total: total))
                    }))
        }
        if file.kind == .pdf || file.kind == .slides {
            out.append(
                .item(
                    MenuItem("Choose pages…", id: "pages") {
                        askPages(PagesAsk(form: form == .auto ? .native : form, total: total))
                    }))
        }
        if file.kind == .image {
            let edge = file.send?.edge
            out += [.separator, .head("Image size")]
            for (title, value) in [
                ("Automatic", Int?.none), ("Standard (1568 px)", 1568), ("Small (1024 px)", 1024),
            ] {
                out.append(
                    .item(
                        MenuItem(title, isCurrent: edge == value, id: "edge-\(title)") {
                            model.setEdge(value, for: id)
                        }))
            }
        }
        out.append(.separator)
        if file.pastedText != nil {
            out.append(.item(MenuItem("Insert as text instead") { model.insertInstead(id) }))
        }
        if let origin = file.origin {
            out.append(
                .item(
                    MenuItem("Show in the file manager") {
                        NSWorkspace.shared.activateFileViewerSelecting([
                            URL(fileURLWithPath: origin)
                        ])
                    }))
        }
        out.append(.item(MenuItem("Remove") { model.removeFile(id) }))
        return out
    }
}

/// "Choose pages…" or "Pages as images…": the form the range goes in, and the file's pages.
struct PagesAsk: Hashable {
    var form: FileForm
    var total: Int
}

/// The pages popover (plan 7.3): "From [ 1 ] to [ 12 ]", then the button that applies it.
struct PagesPopover: View {
    let ask: PagesAsk
    let apply: (ClosedRange<Int>) -> Void
    @State private var from = 1
    @State private var to = 1
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            HStack(spacing: Tokens.Space.sp6) {
                Text("From").lowFont(.small)
                field(A11y.text("From"), $from)
                Text("to").lowFont(.small)
                field(A11y.text("To"), $to)
            }
            HStack {
                Spacer()
                LowButton(ask.form == .pages ? "Send as images" : "Send these pages", size: .small)
                {
                    let a = min(max(from, 1), ask.total)
                    let b = min(max(to, a), ask.total)
                    apply(a...b)
                }
            }
        }
        .padding(Tokens.Space.sp12)
        .onAppear {
            from = 1
            to = ask.total
        }
    }

    private func field(_ name: String, _ value: Binding<Int>) -> some View {
        TextField(name, value: value, format: .number)
            .textFieldStyle(.roundedBorder)
            .frame(width: 56)
            .accessibility(A11yDescriptor(.textField, name, value: "\(value.wrappedValue)"))
    }
}

/// The choice rows (plan 7.4), between the tray and the text: two at most, then a line
/// that counts the rest.
struct ChoiceRows: View {
    let model: ComposerModel
    @Environment(\.look) private var look

    var body: some View {
        let rows = model.choiceRows
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            ForEach(rows.prefix(ComposerFiles.choiceRows)) { row in
                ChoiceRowView(row: row) { [model] offer in model.choose(offer, for: row.file) }
                    .transition(.opacity)
            }
            if rows.count > ComposerFiles.choiceRows {
                Text(ComposerFiles.moreChoices(rows.count - ComposerFiles.choiceRows))
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            }
        }
        .animation(look.animation(.fast), value: rows.map(\.id))
    }
}

/// One choice row: a banner, the one place a tinted fill sits behind a sentence. The
/// `alert` glyph and the sentence at the left, at most three small buttons at the right (on
/// a line of their own when the box is narrow), "Remove" last as a ghost button.
struct ChoiceRowView: View {
    let row: ChoiceRow
    let choose: (Offer) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let tone: ColorRole = row.blocked ? .error : .warning
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: Tokens.Space.sp8) {
                sentence(tone)
                Spacer(minLength: Tokens.Space.sp8)
                buttons
            }
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                sentence(tone)
                HStack {
                    Spacer(minLength: 0)
                    buttons
                }
            }
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp8)
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                .fill(look.layer(row.blocked ? .errorSoft : .warningSoft))
        )
        .accessibilityElement(children: .contain)
        .accessibility(
            A11yDescriptor(.group, A11y.needsAChoice(row.name), value: row.sentence),
            grouping: .contain)
    }

    private func sentence(_ tone: ColorRole) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp6) {
            LowIcon(.alert, size: .small).foregroundStyle(look.color(tone))
            Text(row.sentence)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityHidden(true)
    }

    private var buttons: some View {
        HStack(spacing: Tokens.Space.sp6) {
            ForEach(row.offers, id: \.self) { offer in
                LowButton(
                    offer.label, variant: offer.id == .remove ? .ghost : .secondary, size: .small
                ) { choose(offer) }
                .fixedSize()
                .accessibility(A11yDescriptor(.button, ComposerFiles.spoken(offer.label)))
            }
        }
    }
}

/// While files are dragged over the chat: centred in the composer, the `paperclip` at 16 in
/// `accent` and the words in `ui_medium` `text` (plan 7.5).
struct DropWords: View {
    let words: String
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowIcon(.paperclip).foregroundStyle(look.color(.accent))
            Text(words).lowFont(.uiMedium).foregroundStyle(look.color(.text))
        }
        .accessibilityHidden(true)
    }
}

/// The new-session state's profile choice (5.17, 6.12, F5-03): a segmented control of the
/// profiles (a picker past four), named "Profile". It shows above the composer while a
/// session has no turns, and can stand in the chat area's "Start a session" state over
/// `AppModel.newProfile`; the profile is fixed once the first message is sent.
public struct ProfileChoice: View {
    let profiles: [ProfileInfo]
    let current: String
    let choose: @MainActor (String) -> Void

    public init(
        profiles: [ProfileInfo], current: String, choose: @escaping @MainActor (String) -> Void
    ) {
        self.profiles = profiles
        self.current = current
        self.choose = choose
    }

    /// Over a session's composer: its profile, and a change goes to the app.
    init(model: ComposerModel, profiles: [ProfileInfo]) {
        self.init(profiles: profiles, current: model.profile) { [model] in
            model.chooseProfile($0)
        }
    }

    public var body: some View {
        let current = current
        let choose = choose
        if profiles.count <= ProfileWords.segmentsAtMost {
            Segmented(
                A11y.profile,
                selection: Binding(get: { current }, set: { choose($0) }),
                segments: profiles.map { Segment($0.id, ProfileWords.name($0)) }
            )
            .fixedSize()
            .help(profiles.first { $0.id == current }?.about ?? "")
        } else {
            LowPicker(
                profiles.first { $0.id == current }.map(ProfileWords.name) ?? current,
                name: A11y.profile, kind: .outlined,
                menu: profiles.map { profile in
                    .item(
                        MenuItem(
                            ProfileWords.name(profile), detail: profile.about,
                            isCurrent: profile.id == current, id: profile.id
                        ) { choose(profile.id) })
                })
        }
    }
}

/// Words for assistive technology that no element carries ("Attached Pasted image").
enum Announce {
    @MainActor static func post(_ words: String) {
        guard let app = NSApp else { return }
        NSAccessibility.post(
            element: app, notification: .announcementRequested,
            userInfo: [
                .announcement: words,
                .priority: NSAccessibilityPriorityLevel.medium.rawValue,
            ])
    }
}

/// The drop target of the chat area (plan-attachments 7.5): the transcript and the
/// composer take files; the composer is where they land and what shows it. Nothing is read
/// until the drop: the words come from the names on the drag pasteboard.
struct ChatDrop: DropDelegate {
    let composer: ComposerModel

    /// The paths being dragged, a folder's ending in `/`.
    @MainActor static func dragged() -> [String] {
        let urls =
            NSPasteboard(name: .drag).readObjects(
                forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
            ?? []
        return ComposerTextView.paths(urls)
    }

    func validateDrop(info: DropInfo) -> Bool {
        info.hasItemsConforming(to: [.fileURL])
    }

    func dropEntered(info: DropInfo) {
        MainActor.assumeIsolated { composer.dragging(ChatDrop.dragged()) }
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        DropProposal(operation: .copy)
    }

    func dropExited(info: DropInfo) {
        MainActor.assumeIsolated { composer.dragging(nil) }
    }

    func performDrop(info: DropInfo) -> Bool {
        MainActor.assumeIsolated {
            let paths = ChatDrop.dragged()
            composer.dragging(nil)
            guard !paths.isEmpty else { return false }
            composer.drop(paths)
            return true
        }
    }
}
