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

    /// The memory-fit bar's plan of a host's plan (`models.plan`).
    public init(_ parts: LowProtocol.MemoryParts) {
        self.init(
            weightsMb: parts.weightsMib, kvCacheMb: parts.kvMib, computeMb: parts.computeMib,
            budgetMb: parts.budgetMib)
    }
}

/// What assistive technology finds on the model manager and in the sidebar foot (8.3), in
/// reading order. The views take their roles, names and values from these functions, and
/// the tests compare the whole outline of each view with the expected one.
///
/// `tree` is the page as nested elements; `page` is the same, flat, every element with its
/// value and state; `parity` is what the parity outline lists of it (12.4): the controls,
/// headings and groups, plain text only for the fit chips.
public enum ModelsOutline {
    /// An element and how deep it is nested.
    public struct Node: Hashable, Sendable, CustomStringConvertible {
        public var depth: Int
        public var descriptor: A11yDescriptor

        public init(_ depth: Int, _ descriptor: A11yDescriptor) {
            self.depth = depth
            self.descriptor = descriptor
        }

        public var description: String {
            String(repeating: "  ", count: depth) + descriptor.description
        }
    }

    /// The outline of the page on its current view; `canStartSession`: the page was given
    /// a way to start a session (`ModelsView.onStartSession`); `sidebar`: whether the
    /// sidebar is open, when the page was given the sidebar toggle.
    @MainActor public static func page(
        _ model: ModelsModel, canStartSession: Bool = false, sidebar: Bool? = nil
    ) -> [A11yDescriptor] {
        tree(model, canStartSession: canStartSession, sidebar: sidebar).map(\.descriptor)
    }

    /// What the parity outline lists of the page (`outline-models.txt`): no plain text but
    /// the fit chips, no skeletons.
    @MainActor public static func parity(_ model: ModelsModel, sidebar: Bool? = nil) -> [Node] {
        tree(model, sidebar: sidebar).filter { node in
            let d = node.descriptor
            if d.name == Skeleton.descriptor.name { return false }
            return d.role != .text || FitVerdict.allCases.contains { $0.word == d.name }
        }
    }

    /// The page as nested elements.
    @MainActor public static func tree(
        _ model: ModelsModel, canStartSession: Bool = false, sidebar: Bool? = nil
    ) -> [Node] {
        var out = flat(head(model, sidebar: sidebar), radiosNested: true)
        if let problem = model.problem {
            out += flat([
                Banner.descriptor(problem, kind: .error),
                IconButton.descriptor(name: ToastView.closeName),
            ])
        }
        out += machineTree(model)
        guard model.overview != nil else {
            return out + (model.isLooking ? [Node(0, Skeleton.descriptor)] : [])
        }
        switch model.tab {
        case .library:
            out += flat(
                model.activeDownloads.flatMap { download($0, canStartSession: canStartSession) })
            let cards = model.libraryCards
            if cards.isEmpty {
                out += flat(empty(.installed))
            } else {
                out += cards.flatMap(cardTree)
                out.append(Node(0, LowButton.descriptor(ModelsWords.addModel)))
            }
            let cloud = model.cloudRows
            if !cloud.isEmpty {
                out.append(Node(0, A11yDescriptor(.heading, ModelsWords.cloud)))
                out += cloud.map { Node(0, cloudRow($0)) }
            }
            out += flat(filesKept(model.modelsFolder))
        case .discover:
            out += flat(discover(model))
        case .activity:
            out += flat(activity(model, canStartSession: canStartSession))
        }
        if let card = model.detailCard {
            out += detailTree(model, card: card)
        }
        return out
    }

    private static func flat(_ descriptors: [A11yDescriptor], radiosNested: Bool = false)
        -> [Node]
    {
        descriptors.map { d in
            Node(radiosNested && d.role == .radio ? 1 : 0, d)
        }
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

    // MARK: This computer

    /// The machine line (plan-frontier 5.4): its group with the memory rail inside, and
    /// "Check again"; while the host looks, the words that say so; with llama.cpp missing,
    /// the warning that takes its place.
    @MainActor static func machineTree(_ model: ModelsModel) -> [Node] {
        guard let summary = model.machine, !model.isLooking, !summary.serverMissing else {
            return flat(machine(model.machine, looking: model.isLooking))
        }
        var out = [Node(0, machineCard(summary))]
        if let rail = model.memoryRail { out.append(Node(1, railDescriptor(rail))) }
        out.append(Node(0, LowButton.descriptor(ModelsWords.checkAgain)))
        return out
    }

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

    /// The memory rail: an image named Memory, what each running model takes its value.
    public static func railDescriptor(_ rail: ModelsModel.MemoryRail) -> A11yDescriptor {
        A11yDescriptor(.image, A11y.memory, value: rail.spoken)
    }

    // MARK: The Library

    /// A model's card: its group, and inside it the fit chip of a stopped model, the load
    /// sequence of a loading one, its one button, `More actions` and the memory-fit bar.
    public static func cardTree(_ card: ModelsModel.Card) -> [Node] {
        var out = [Node(0, cardGroup(card))]
        if card.state == .stopped {
            out.append(Node(1, A11yDescriptor(.text, FitVerdict(card.fit).word)))
        }
        if let load = card.load {
            out.append(
                Node(
                    1,
                    LoadSequence.descriptor(
                        model: card.id, stage: load.stage, etaMs: load.etaMs, elapsed: 0)))
        }
        out += card.actions.map { Node(1, LowButton.descriptor($0.label)) }
        if !card.menu.isEmpty {
            out.append(Node(1, IconButton.descriptor(name: A11y.moreActions, hasMenu: true)))
        }
        if let memory = card.memory {
            out.append(Node(1, FitBar.descriptor(MemoryPlan(memory))))
        }
        return out
    }

    /// A model's card and its buttons, flat.
    public static func card(_ card: ModelsModel.Card) -> [A11yDescriptor] {
        cardTree(card).map(\.descriptor).filter { $0.role != .text }
    }

    /// A card: a group named by the model's id; its value the chips of its title row, then
    /// the meta line, which says "default" in place of the chip.
    public static func cardGroup(_ card: ModelsModel.Card) -> A11yDescriptor {
        A11yDescriptor(
            .group, A11y.modelCard(card.id),
            value: cardChips(card).filter { $0 != ModelsWords.defaultChip }
                .joined(separator: ", ") + meta(card))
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
        let line = [card.file, card.facts, card.isDefault ? "default" : nil].compactMap { $0 }
            .filter { !$0.isEmpty }.joined(separator: " · ")
        // A running model's facts: "reads 118 tok/s · writes 12.4 tok/s".
        let facts = card.measured.map { ", \($0)" }.joined()
        return (line.isEmpty ? "" : ", " + line) + facts
    }

    /// A cloud provider's row: a group named by its heading, its line the value.
    public static func cloudRow(_ row: ModelsModel.CloudRow) -> A11yDescriptor {
        A11yDescriptor(.group, row.title, value: row.line)
    }

    // MARK: The detail panel

    /// The detail panel (6.5): a group named "Details of {model}", holding the memory-fit
    /// bar of the plan, the context and KV cache controls, a running model's sessions and
    /// log, Benchmark, Remove… and the close button.
    @MainActor static func detailTree(_ model: ModelsModel, card: ModelsModel.Card) -> [Node] {
        var out = [Node(0, A11yDescriptor(.group, ModelsWords.details(of: card.id)))]
        out.append(Node(1, IconButton.descriptor(name: ModelsWords.closeDetail)))
        if let plan = model.plan {
            if let parts = plan.parts {
                out.append(Node(1, FitBar.descriptor(MemoryPlan(parts))))
            }
            out.append(Node(1, A11yDescriptor(.text, FitVerdict(plan.fit).word)))
            for (name, labels, selected) in [
                (
                    ModelsWords.contextSize,
                    ModelsModel.contextSizes.map(ModelsFormat.context),
                    ModelsModel.contextSizes.firstIndex(of: plan.ctx)
                ),
                (
                    ModelsWords.kvCache, ModelsModel.kvTypes,
                    ModelsModel.kvTypes.firstIndex(of: plan.kv)
                ),
            ] {
                let d = Segmented<Int>.descriptor(name: name, labels: labels, selected: selected)
                out.append(Node(1, d.group))
                out += d.segments.map { Node(2, $0) }
            }
        }
        let sessions = model.sessions(of: card.id)
        if !sessions.isEmpty {
            out.append(Node(1, A11yDescriptor(.list, ModelsWords.sessionsUsing)))
            out += sessions.map {
                Node(2, A11yDescriptor(.button, "\($0.id)", value: $0.state.words))
            }
        }
        if let lines = model.logs[card.id], !lines.isEmpty, card.server != nil {
            out.append(Node(1, A11yDescriptor(.group, ModelsWords.serverLog)))
            out.append(Node(1, LowButton.descriptor(ModelsWords.openLogFile)))
        }
        for action in [ModelsModel.Card.Action.benchmark, .remove]
        where card.menu.contains(action) {
            out.append(Node(1, LowButton.descriptor(action.label)))
        }
        return out
    }

    // MARK: Discover

    /// Discover: the search field, the filter chips, "Add from Hugging Face…", "Look up …"
    /// for an address, the rows, the folded row and where the files are kept.
    @MainActor static func discover(_ model: ModelsModel) -> [A11yDescriptor] {
        var out = [SearchField.descriptor(ModelsWords.searchCatalog, value: model.query)]
        out += ModelsModel.CatalogFilter.allCases.map {
            IconButton.descriptor(name: $0.label, isOn: model.filters.contains($0))
        }
        out.append(LowButton.descriptor(ModelsWords.addFromHuggingFace))
        if model.queryAddress != nil {
            out.append(LowButton.descriptor(ModelsWords.lookUpOnHuggingFace))
        }
        let rows = model.discoverRows
        out += rows.flatMap(catalogRow)
        if rows.isEmpty, !model.filters.isEmpty || !model.query.isEmpty {
            out.append(A11yDescriptor(.text, ModelsWords.noMatches))
        }
        if model.hiddenCount > 0 { out += hiddenRow(model.hiddenCount) }
        out += filesKept(model.modelsFolder)
        return out
    }

    /// A catalog row and its button: Download, the ring while it downloads, Run once it is
    /// installed and stopped.
    public static func catalogRow(_ row: ModelsModel.CatalogRow) -> [A11yDescriptor] {
        var out = [catalogGroup(row)]
        switch row.action {
        case .download:
            out.append(LowButton.descriptor(ModelsWords.download))
        case .tooBig:
            out.append(LowButton.descriptor(ModelsWords.download, isEnabled: false))
        case .downloading:
            if let fraction = row.fraction {
                out.append(
                    ProgressBar.descriptor(
                        A11y.progress("\(ModelsWords.downloading) \(row.entry.name)"),
                        value: fraction))
            }
        case .installed:
            if row.installedID != nil, !row.isRunning {
                out.append(LowButton.descriptor(ModelsWords.run))
            }
        }
        return out
    }

    /// A catalog row: named by the model; its value the verdict, what it is, its licence,
    /// its size, and "Installed", "Running" or "Downloading".
    public static func catalogGroup(_ row: ModelsModel.CatalogRow) -> A11yDescriptor {
        var parts = [
            row.verdict, row.entry.about, row.entry.license, "\(ModelsWords.from) \(row.size)",
        ]
        switch row.action {
        case .installed: parts.append(row.isRunning ? ModelsWords.running : ModelsWords.installed)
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

    // MARK: Activity

    /// Activity: its items newest first, or the empty state; "Clear finished" when a
    /// download has finished.
    @MainActor static func activity(_ model: ModelsModel, canStartSession: Bool)
        -> [A11yDescriptor]
    {
        let items = model.activity
        guard !items.isEmpty else { return empty(.downloads) }
        var out: [A11yDescriptor] = []
        for item in items {
            switch item {
            case .load(let row): out += load(row)
            case .download(let d): out += download(d, canStartSession: canStartSession)
            case .benchmark(let b): out.append(benchmark(b))
            }
        }
        if model.downloads.contains(where: { $0.state == .finished }) {
            out.append(LowButton.descriptor(ModelsWords.clearFinished))
        }
        return out
    }

    /// A load: its load sequence and Cancel, or the failure and Try again.
    public static func load(_ row: ModelsModel.LoadRow) -> [A11yDescriptor] {
        if let failure = row.failure {
            return [
                A11yDescriptor(.row, row.id, value: "\(ModelsWords.couldNotLoad), \(failure)"),
                LowButton.descriptor(ModelsModel.Card.Action.tryAgain.label),
            ]
        }
        return [
            LoadSequence.descriptor(
                model: row.id, stage: row.progress.stage, etaMs: row.progress.etaMs, elapsed: 0),
            LowButton.descriptor(ModelsModel.Card.Action.cancel.label),
        ]
    }

    /// A Benchmark: a row named "Benchmark {model}", its words the value.
    public static func benchmark(_ row: ModelsModel.BenchRow) -> A11yDescriptor {
        A11yDescriptor(.row, ModelsWords.benchmark(row.model), value: row.words)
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

    // MARK: Empty states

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
            [EmptyState.descriptor(ModelsWords.noActivity, message: ModelsWords.noActivityText)]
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

    /// The sidebar foot's rows (6.1.1, D2-19): the local model, the transfers row while
    /// downloads are under way, and the row of Local models, Usage and Settings.
    public static func foot(_ foot: JobsModel.Foot, route: Route?) -> [A11yDescriptor] {
        var out: [A11yDescriptor] = []
        if let local = foot.local {
            out.append(localModel(local))
            if local.canStop { out.append(A11yDescriptor(.button, A11y.stopModel)) }
        }
        if let transfers = foot.transfers { out.append(transfersRow(transfers)) }
        out.append(NavRow.descriptor(A11y.localModels, isSelected: route == .models))
        out.append(NavRow.descriptor(A11y.usage, isSelected: route == .usage))
        out.append(NavRow.descriptor(A11y.settings, isSelected: false))
        return out
    }

    /// The local model row (8.3): "Local model bonsai-2.5-27b", its value "Ready".
    public static func localModel(_ local: JobsModel.Foot.Local) -> A11yDescriptor {
        A11yDescriptor(.button, A11y.localModel(local.name), value: local.spoken)
    }

    /// The transfers row: a button with a menu-like tray, named "Downloads", its value the
    /// count and the share done ("2 downloads, 62 percent", 8.3).
    public static func transfersRow(_ transfers: JobsModel.Foot.Transfers) -> A11yDescriptor {
        let value =
            transfers.spoken.isEmpty
            ? transfers.count : "\(transfers.count), \(transfers.spoken)"
        return A11yDescriptor(.button, A11y.downloads, value: value)
    }

    /// A download row of the foot's tray: named by the model, its value the percentage and
    /// the time left.
    public static func footDownload(_ download: JobsModel.Download) -> A11yDescriptor {
        A11yDescriptor(
            .button, download.name,
            value: download.footLine.replacingOccurrences(of: " · ", with: ", "))
    }
}
