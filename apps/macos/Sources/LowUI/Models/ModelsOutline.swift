import LowModels
import LowProtocol

extension FitVerdict {
    /// The chip of the fit planner's verdict (5.10): "Fits", "Tight" or "Too big"; "Unknown"
    /// when the host could not read the file.
    public init(_ fit: Fit) {
        switch fit {
        case .fits: self = .fits
        case .tight: self = .tight
        case .noFit: self = .tooBig
        case .unknown: self = .unknown
        }
    }
}

extension MemoryPlan {
    /// The memory-fit bar's plan of a model's card.
    public init(_ parts: ModelsModel.MemoryParts) {
        self.init(
            weightsMb: parts.weightsMib, kvCacheMb: parts.kvCacheMib,
            computeMb: parts.computeMib, budgetMb: parts.budgetMib)
    }
}

/// What assistive technology finds on the model manager and in the sidebar foot (8.3), in
/// reading order. The views take their roles, names and values from these functions, and
/// the tests compare the whole outline of each view with the expected one.
public enum ModelsOutline {
    /// The outline of the page on its current view; `canStartSession`: the page was given
    /// a way to start a session (`ModelsView.onStartSession`); `sidebar`: whether the
    /// sidebar is open, when the page was given the sidebar toggle.
    @MainActor public static func page(
        _ model: ModelsModel, canStartSession: Bool = false, sidebar: Bool? = nil
    ) -> [A11yDescriptor] {
        var out = head(model, sidebar: sidebar)
        if let problem = model.problem {
            out += [
                Banner.descriptor(problem, kind: .error),
                IconButton.descriptor(name: ToastView.closeName),
            ]
        }
        out += machine(model.machine, looking: model.isLooking)
        guard model.overview != nil else {
            return out + (model.isLooking ? [Skeleton.descriptor] : [])
        }
        switch model.tab {
        case .library:
            out += model.activeDownloads.flatMap { download($0, canStartSession: canStartSession) }
            let cards = model.installedCards
            out += cards.isEmpty ? empty(.installed) : cards.flatMap(card) + addButtons
            // Until MAC-MODELS draws the Library, the running servers follow the cards.
            if !model.runningCards.isEmpty { out += running(model) }
            out += filesKept(model.modelsFolder)
        case .discover:
            out += model.catalogRows.flatMap(catalogRow)
            if model.hiddenCount > 0 { out += hiddenRow(model.hiddenCount) }
            out += filesKept(model.modelsFolder)
        case .activity:
            let downloads = model.downloads
            if downloads.isEmpty {
                out += empty(.downloads)
            } else {
                out += downloads.flatMap { download($0, canStartSession: canStartSession) }
                if downloads.contains(where: { $0.state == .finished }) {
                    out.append(LowButton.descriptor(ModelsWords.clearFinished))
                }
            }
        }
        return out
    }

    /// The running servers: a card each, with its log.
    @MainActor static func running(_ model: ModelsModel) -> [A11yDescriptor] {
        var out: [A11yDescriptor] = []
            let cards = model.runningCards
            if cards.isEmpty { out += empty(.running) }
            for c in cards {
                out += card(c)
                if let lines = model.logs[c.id], !lines.isEmpty {
                    out += [
                        A11yDescriptor(.group, ModelsWords.serverLog),
                        LowButton.descriptor(ModelsWords.openLogFile),
                    ]
                }
            }
        return out
    }

    /// The sidebar toggle when there is one (`sidebar`: whether the sidebar is open), the
    /// title, and the view switch, its radios named by the views.
    @MainActor public static func head(_ model: ModelsModel, sidebar: Bool? = nil)
        -> [A11yDescriptor]
    {
        let tabs = ModelsModel.Tab.allCases
        let switcher = Segmented<ModelsModel.Tab>.descriptor(
            name: A11y.localModelsView, labels: tabs.map(\.label),
            selected: tabs.firstIndex(of: model.tab))
        let toggle = sidebar.map {
            [
                IconButton.descriptor(
                    name: A11y.sidebar, isOn: $0, shortcut: KeyAction.sidebar.defaultChord)
            ]
        }
        return (toggle ?? []) + [title, switcher.group] + switcher.segments
    }

    /// "Add from Hugging Face…" and "Add a .gguf file…".
    public static let addButtons = [
        LowButton.descriptor(ModelsWords.addFromHuggingFace),
        LowButton.descriptor(ModelsWords.addFile),
    ]

    /// The page's title.
    public static let title = A11yDescriptor(.heading, ModelsWords.title)

    /// While the host looks at this computer: the spinner glyph and its words.
    public static let looking = A11yDescriptor(.status, ModelsWords.lookingAtComputer)

    /// The machine card, or while the host looks the words that say so, or the warning
    /// that takes its place when llama.cpp is missing.
    public static func machine(_ summary: ModelsModel.MachineSummary?, looking: Bool)
        -> [A11yDescriptor]
    {
        if looking { return [Self.looking] }
        guard let summary else { return [] }
        if summary.serverMissing {
            return [
                Banner.descriptor(ModelsWords.serverMissing, kind: .warning),
                LowButton.descriptor(ModelsWords.locate),
                LowButton.descriptor(ModelsWords.checkAgain),
            ]
        }
        return [
            machineCard(summary),
            LowButton.descriptor(ModelsWords.checkAgain),
        ]
    }

    /// The machine card itself: a group named "This computer", its line the value.
    public static func machineCard(_ summary: ModelsModel.MachineSummary) -> A11yDescriptor {
        A11yDescriptor(.group, A11y.thisComputer, value: summary.line)
    }

    /// A model's card and its buttons.
    public static func card(_ card: ModelsModel.Card) -> [A11yDescriptor] {
        var out = [cardGroup(card)]
        out += card.actions.map { LowButton.descriptor($0.label) }
        // Under the title row and its buttons, and read after them (12.5).
        if let memory = card.memory { out.append(FitBar.descriptor(MemoryPlan(memory))) }
        return out
    }

    /// A card: a group named by the model's id; its value the chips, then the meta line.
    public static func cardGroup(_ card: ModelsModel.Card) -> A11yDescriptor {
        A11yDescriptor(
            .group, A11y.modelCard(card.id),
            value: cardChips(card).joined(separator: ", ") + meta(card))
    }

    /// The chips of a card's title row: "Running" or the fit of a stopped model, and
    /// "Default".
    public static func cardChips(_ card: ModelsModel.Card) -> [String] {
        var chips: [String] = []
        switch card.state {
        case .running: chips.append(ModelsWords.running)
        case .loading: chips.append(ModelsWords.loading)
        case .failed: chips.append(ModelsWords.couldNotLoad)
        case .stopped: break
        }
        if card.isDefault { chips.append(ModelsWords.defaultChip) }
        if card.state == .stopped { chips.append(FitVerdict(card.fit).word) }
        return chips
    }

    private static func meta(_ card: ModelsModel.Card) -> String {
        let line = [card.file, card.facts].compactMap { $0 }.filter { !$0.isEmpty }
            .joined(separator: " · ")
        // A running model's facts: "Input 118 tok/s, Output 12.4 tok/s".
        let facts = card.measured.map { ", \($0.label) \($0.value)" }.joined()
        return (line.isEmpty ? "" : ", " + line) + facts
    }

    /// A download row, its bar and its buttons ("Start a session" only where the app can
    /// start one).
    public static func download(_ download: JobsModel.Download, canStartSession: Bool = false)
        -> [A11yDescriptor]
    {
        var out = [downloadRow(download)]
        if let fraction = download.fraction {
            out.append(ProgressBar.descriptor(progressName(download), value: fraction))
        }
        out += download.actions.filter { $0 != .startSession || canStartSession }.map {
            LowButton.descriptor($0.label)
        }
        return out
    }

    /// A download row: named by its file; its value the percentage and the facts.
    public static func downloadRow(_ download: JobsModel.Download) -> A11yDescriptor {
        let value = [download.percent, download.facts].compactMap { $0 }
            .joined(separator: ", ")
        return A11yDescriptor(.row, download.file, value: value)
    }

    /// What a download's bar measures: "Downloading granite-4.2-8b-Q4_K_M.gguf".
    public static func progressName(_ download: JobsModel.Download) -> String {
        A11y.progress("\(ModelsWords.downloading) \(download.file)")
    }

    /// A catalog row and its button.
    public static func catalogRow(_ row: ModelsModel.CatalogRow) -> [A11yDescriptor] {
        var out = [catalogGroup(row)]
        switch row.action {
        case .download:
            out.append(LowButton.descriptor(ModelsWords.download))
        case .tooBig:
            out.append(LowButton.descriptor(ModelsWords.download, isEnabled: false))
        case .installed, .downloading:
            break
        }
        return out
    }

    /// A catalog row: named by the model; its value what it is, its licence, its size,
    /// its fit, and "Installed" or "Downloading".
    public static func catalogGroup(_ row: ModelsModel.CatalogRow) -> A11yDescriptor {
        var parts = [
            row.entry.about, row.entry.license, "\(ModelsWords.from) \(row.size)",
            FitVerdict(row.entry.fit).word,
        ]
        switch row.action {
        case .installed: parts.append(ModelsWords.installed)
        case .downloading: parts.append(ModelsWords.downloading)
        case .download, .tooBig: break
        }
        return A11yDescriptor(.row, row.entry.name, value: parts.joined(separator: ", "))
    }

    /// The folded row of the models that are too big, and "Show".
    public static func hiddenRow(_ count: Int) -> [A11yDescriptor] {
        [
            A11yDescriptor(.text, ModelsWords.hidden(count)),
            LowButton.descriptor(ModelsWords.show),
        ]
    }

    /// The lists that can be empty, each with its empty state (6.12).
    public enum Empty: Hashable, Sendable {
        case installed
        case downloads
        case running
    }

    /// The empty state of a list (6.12) and its button.
    public static func empty(_ list: Empty) -> [A11yDescriptor] {
        switch list {
        case .installed:
            [
                EmptyState.descriptor(ModelsWords.noModels, message: ModelsWords.noModelsText),
                LowButton.descriptor(ModelsWords.browseCatalog),
                LowButton.descriptor(ModelsWords.addFile),
            ]
        case .downloads:
            [EmptyState.descriptor(ModelsWords.noDownloads, message: ModelsWords.noDownloadsText)]
        case .running:
            [
                EmptyState.descriptor(
                    ModelsWords.noneRunning, message: ModelsWords.noneRunningText),
                LowButton.descriptor(ModelsWords.showInstalled),
            ]
        }
    }

    /// Where the files are kept.
    public static func filesKept(_ folder: String?) -> [A11yDescriptor] {
        folder.map { [A11yDescriptor(.text, ModelsWords.filesKept(in: $0))] } ?? []
    }

    // MARK: The sidebar foot

    /// The sidebar foot's rows (6.1.1): the local model, the downloads under way, and the
    /// navigation rows.
    public static func foot(_ foot: JobsModel.Foot, route: Route?) -> [A11yDescriptor] {
        var out: [A11yDescriptor] = []
        if let local = foot.local {
            out.append(localModel(local))
            if local.canStop { out.append(A11yDescriptor(.button, A11y.stopModel)) }
        }
        out += foot.downloads.map(footDownload)
        if let more = foot.moreLine { out.append(A11yDescriptor(.button, more)) }
        out.append(NavRow.descriptor(A11y.localModels, isSelected: route == .models))
        out.append(NavRow.descriptor(A11y.usage, isSelected: route == .usage))
        out.append(NavRow.descriptor(A11y.settings, isSelected: false))
        return out
    }

    /// The local model row (8.3): "Local model bonsai-2.5-27b", its value "Ready".
    public static func localModel(_ local: JobsModel.Foot.Local) -> A11yDescriptor {
        A11yDescriptor(.button, A11y.localModel(local.name), value: local.spoken)
    }

    /// A download row of the foot: named by the model, its value the percentage and the
    /// time left.
    public static func footDownload(_ download: JobsModel.Download) -> A11yDescriptor {
        A11yDescriptor(
            .button, download.name,
            value: download.footLine.replacingOccurrences(of: " · ", with: ", "))
    }
}
