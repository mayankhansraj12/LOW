import LowModels
import LowProtocol
import SwiftUI

/// The native Settings window (ui-spec 6.4, 9.2): 780 x 560 at least, the navigation at the
/// left (220, `sidebar`) with a search field and a row per section, and the section's page
/// at the right (padding 32, a column of at most 680). There is no "Back" row on macOS.
/// It loads the settings when it opens, draws with the look they set, and drops a key
/// typed and not saved when it closes.
public struct SettingsView: View {
    let model: SettingsModel

    public init(model: SettingsModel) {
        self.model = model
    }

    public var body: some View {
        SettingsWindow(model: model)
            .lowRoot(settings: model)
            .frame(
                minWidth: Tokens.Layout.settingsWindowMacos.width,
                minHeight: Tokens.Layout.settingsWindowMacos.height
            )
            .task { await model.load() }
            .onDisappear { model.windowClosed() }
    }
}

/// The Settings scene's content for the app: the settings window, and the way back to the
/// main window. "Run setup again" and "Open the model manager" change the main window's
/// route (`AppModel` sets those hooks) and bring it forward.
///
///     Settings { SettingsRoot(model: model) }
public struct SettingsRoot: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    public init(model: AppModel) {
        self.model = model
    }

    /// The id of the main window's scene.
    public static let mainWindow = "main"

    public var body: some View {
        SettingsView(model: model.settings)
            .onAppear {
                let open = openWindow
                model.showMainWindow = { open(id: SettingsRoot.mainWindow) }
            }
    }
}

/// The navigation and the page, drawn with the look in the environment.
struct SettingsWindow: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: 0) {
            SettingsNav(model: model)
            Rectangle()
                .fill(look.color(.borderSubtle))
                .frame(width: Tokens.Stroke.hairline)
            SettingsContent(model: model)
        }
        .foregroundStyle(look.color(.text))
        .background(look.color(.background))
    }
}

/// The navigation (6.4): padding 8, a small search field, then a row per section with its
/// icon. While a query stands, sections without a match are drawn in `text_disabled`.
struct SettingsNav: View {
    @Bindable var model: SettingsModel
    @Environment(\.look) private var look

    /// The search field's name and placeholder, as the mockup words it.
    static let searchName = A11y.searchSettings

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            SearchField(SettingsNav.searchName, text: $model.query)
                .padding(.vertical, Tokens.Space.sp6)
            ForEach(SettingsSection.allCases) { section in
                NavRow(
                    section.title, icon: Icon(rawValue: section.icon) ?? .settings,
                    isSelected: model.section == section
                ) {
                    model.open(section)
                }
                .disabled(model.isDimmed(section))
            }
            Spacer(minLength: 0)
        }
        .padding(Tokens.Space.sp8)
        .frame(width: Tokens.Layout.settingsNav)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(look.color(.sidebar))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.settings))
    }
}

/// The page of the open section, under the banner of a failed write.
struct SettingsContent: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        VStack(spacing: 0) {
            if let banner = SettingsContent.banner(model) {
                Banner(
                    banner.text, kind: banner.kind,
                    onClose: banner.closes ? { model.dismissError() } : nil)
            }
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
                        SettingsHead(section: model.section, fileStore: model.fileStore)
                        page
                    }
                    .frame(maxWidth: Tokens.Layout.settingsColumn, alignment: .leading)
                    .padding(Tokens.Space.sp32)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .onChange(of: model.revealed) { _, row in
                    if let row { proxy.scrollTo(row, anchor: .center) }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(look.color(.background))
    }

    @ViewBuilder private var page: some View {
        switch model.section {
        case .general: GeneralPage(model: model)
        case .appearance: AppearancePage(model: model)
        case .providers: ProvidersPage(model: model)
        case .localModels: LocalModelsPage(model: model)
        case .permissions: PermissionsPage(model: model)
        case .mcp: McpPage(model: model)
        case .keybindings: KeybindingsPage(model: model)
        case .context: ContextPage(model: model)
        case .projects: ProjectsPage(model: model)
        case .advanced: AdvancedPage(model: model)
        case .about: AboutPage(model: model)
        }
    }

    /// The banner at the top of the page: a write that failed (it can be closed), else what
    /// could not be read, else why config.toml does not parse.
    static func banner(_ model: SettingsModel) -> (text: String, kind: BannerKind, closes: Bool)? {
        if let error = model.writeError { return (error, .error, true) }
        if let error = model.loadError { return (error, .error, false) }
        if let error = model.settings?.error { return (error, .error, false) }
        return nil
    }
}

/// A row of the catalog drawn with its control: a toggle, a segmented control, a picker or
/// a number field. It takes the highlight while it matches the search, and is disabled,
/// saying why, when the host has no place for it.
struct CatalogRow: View {
    let model: SettingsModel
    let id: String

    init(_ model: SettingsModel, _ id: String) {
        self.model = model
        self.id = id
    }

    var body: some View {
        if let row = SettingsCatalog.row(id) {
            let reason = model.unavailableReason(row)
            content(row)
                .disabled(reason != nil, reason: reason)
                .settingsHighlight(model.isHighlighted(id))
                .id(id)
        }
    }

    @ViewBuilder private func content(_ row: SettingRow) -> some View {
        // One line of note under the label; the rest behind `info` (D2-11).
        let note = SettingsNoteWords.note(row)
        switch row.control {
        case .toggle where note.more == nil:
            SettingsToggleRow(row.label, detail: note.line, isOn: model.toggleBinding(row))
        case .toggle:
            SettingsRow(row.label, detail: note.line) {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsInfo(label: row.label, text: note.more)
                    LowToggle(row.label, isOn: model.toggleBinding(row), labelHidden: true)
                }
            }
        case .segmented(let choices):
            SettingsRow(row.label, detail: note.line) {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsInfo(label: row.label, text: note.more)
                    Segmented(
                        row.label, selection: model.choiceBinding(row),
                        segments: choices.map { Segment($0.value, $0.label) }
                    )
                    .fixedSize()
                }
            }
        case .picker(let choices):
            SettingsRow(row.label, detail: note.line) {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsInfo(label: row.label, text: note.more)
                    ChoicePicker(model: model, row: row, choices: choices)
                }
            }
        case .number(let unit, let range):
            SettingsRow(row.label, detail: note.line) {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsInfo(label: row.label, text: note.more)
                    SettingsNumberField(
                        label: row.label, value: model.numberBinding(row.key ?? row.id),
                        range: range, unit: unit)
                }
            }
        default:
            EmptyView()
        }
    }
}

/// The `info` button of a row whose note was cut to one line: its popover holds the whole
/// note. Nothing without one.
struct SettingsInfo: View {
    /// The row's label, which names the button: "About Theme".
    let label: String
    let text: String?
    @State private var shown = false
    @Environment(\.look) private var look

    var body: some View {
        if let text {
            IconButton(.info, name: A11y.aboutRow(label), size: .small) { shown = true }
                .lowPopover(isPresented: $shown) {
                    Text(text)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.text))
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(width: 300, alignment: .leading)
                }
        }
    }
}

/// An outlined picker of a row's choices; a choice that cannot be written back is disabled
/// with its reason.
struct ChoicePicker: View {
    let model: SettingsModel
    let row: SettingRow
    let choices: [SettingChoice]

    var body: some View {
        let current = model.current(row) ?? .null
        LowPicker(
            row.label(of: current), name: row.label, kind: .outlined,
            menu: choices.map { choice in
                let reason = model.reasonUnavailable(choice, in: row)
                return .item(
                    MenuItem(
                        choice.label, detail: choice.detail, isCurrent: choice.value == current,
                        isEnabled: reason == nil, reason: reason, id: choice.label
                    ) {
                        Task { await model.change(row, to: choice.value) }
                    })
            })
    }
}
