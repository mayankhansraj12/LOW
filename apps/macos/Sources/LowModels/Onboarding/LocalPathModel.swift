import Foundation
import LowClient
import LowProtocol
import Observation

extension OnboardingModel {
    /// Step 2, "On this computer" (ui-spec 6.3): this computer and llama.cpp, the models
    /// that suit it with their fit, and the download of the one chosen.
    @MainActor @Observable public final class LocalPath {
        /// Reading `models.overview`.
        public enum Phase: Hashable, Sendable {
            case idle
            /// "Looking at this computer".
            case looking
            case ready
            case failed(String)
        }

        /// Whether llama.cpp's `llama-server` was found.
        public enum Server: Hashable, Sendable {
            case found(path: String)
            case missing
        }

        /// What Continue would use.
        public enum Choice: Hashable, Sendable {
            /// A model already in config.toml: `local/<id>`.
            case model(String)
            /// A download first: a catalog id, a repository or a link.
            case pull(spec: String, row: String?)
        }

        /// A model row (48 high): the name over a description, the size, the fit chip and
        /// the context it would get.
        public struct Row: Identifiable, Hashable, Sendable {
            public var id: String
            public var name: String
            /// What it is and its licence, or why it does not fit.
            public var detail: String
            /// "1.5 GB".
            public var size: String
            public var fit: Fit
            /// "32K context", when known.
            public var context: String?
            /// The model LOW would pick: an accent chip "Suggested".
            public var isSuggested: Bool
            /// Models that do not fit cannot be selected.
            public var isSelectable: Bool
            /// `local/<id>` when it is ready to use without a download.
            public var model: String?
        }

        /// The row of "Other: a Hugging Face repository or a .gguf file".
        public static let otherID = "other"

        /// How to install llama.cpp here (`low_core::setup::install_command` on macOS).
        public static let installCommand = "brew install llama.cpp"

        public private(set) var phase: Phase = .idle
        public private(set) var overview: ModelsOverview?
        public private(set) var selection: String?
        /// The repository typed in the "Other" row.
        public private(set) var other = ""
        public private(set) var download: Download?
        /// "How to install" copied the install command.
        public private(set) var installCommandCopied = false
        /// The last thing that failed here (llama-server not set, a download not started).
        public private(set) var error: String?
        /// Models this onboarding downloaded, by row: `local/<id>`.
        public private(set) var pulled: [String: String] = [:]
        /// "Choose a file…" is adding the file it picked (`models.add_file`).
        public private(set) var adding = false

        @ObservationIgnored private let ctx: OnboardingContext
        /// A download that Continue was pressed with finished: its model.
        @ObservationIgnored var onCommittedModel: (@MainActor (String) -> Void)?
        @ObservationIgnored private var generation = 0

        init(ctx: OnboardingContext) {
            self.ctx = ctx
        }

        // MARK: What it shows

        /// "This computer: 16 GB memory, Apple M5, about 10.6 GB usable for models".
        public var machineSummary: String? {
            guard let m = overview?.machine else { return nil }
            let ram = OnboardingFormat.wholeMemory(mib: m.ramTotalMb)
            let budget = OnboardingFormat.memory(mib: m.budgetMb)
            return "This computer: \(ram) memory, \(m.cpu), about \(budget) usable for models"
        }

        public var server: Server? {
            guard let m = overview?.machine else { return nil }
            if let path = m.serverBinary, !path.isEmpty { return .found(path: path) }
            return .missing
        }

        /// The installed models, then the catalog's smallest first, then those that do not
        /// fit.
        public var rows: [Row] {
            guard let overview else { return [] }
            let budget = overview.machine.budgetMb
            let catalogByID = Dictionary(
                overview.catalog.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            var rows: [Row] = overview.installed.map { m in
                let entry = catalogByID[m.id]
                let fits = m.fit != .noFit
                return Row(
                    id: m.id, name: entry?.name ?? m.id,
                    detail: fits
                        ? URL(fileURLWithPath: m.path).lastPathComponent
                        : LocalPath.tooBig(
                            needMb: LocalPath.need(bytes: m.bytes), budgetMb: budget),
                    size: OnboardingFormat.bytes(m.bytes), fit: m.fit,
                    context: m.ctx.map { "\(OnboardingFormat.contextK($0)) context" },
                    isSuggested: false, isSelectable: fits, model: m.model)
            }
            let installedIDs = Set(overview.installed.map(\.id))
            let catalog = overview.catalog
                .filter { !installedIDs.contains($0.id) }
                .sorted { $0.smallestGb < $1.smallestGb }
            rows += catalog.map { e in
                let fits = e.fit != .noFit
                return Row(
                    id: e.id, name: e.name,
                    detail: fits
                        ? [e.about, e.license].filter { !$0.isEmpty }.joined(separator: " · ")
                        : LocalPath.tooBig(
                            needMb: LocalPath.need(gb: e.smallestGb), budgetMb: budget),
                    size: OnboardingFormat.bytes(Int((e.smallestGb * 1e9).rounded())), fit: e.fit,
                    context: nil, isSuggested: false, isSelectable: fits, model: pulled[e.id])
            }
            let suggested = suggestedID
            rows = rows.map { row in
                var row = row
                row.isSuggested = row.id == suggested
                return row
            }
            // Models that do not fit are listed last.
            return rows.filter(\.isSelectable) + rows.filter { !$0.isSelectable }
        }

        /// The model LOW would pick: the first installed model that fits, else the catalog
        /// model `low_core::setup::default_pick` chooses.
        public var suggestedID: String? {
            guard let overview else { return nil }
            if let installed = overview.installed.first(where: { $0.fit != .noFit }) {
                return installed.id
            }
            let installedIDs = Set(overview.installed.map(\.id))
            let fitting = overview.catalog
                .filter { !installedIDs.contains($0.id) && $0.fit != .noFit }
                .filter {
                    LocalPath.likelyFits(gb: $0.smallestGb, budgetMb: overview.machine.budgetMb)
                }
                .sorted { $0.smallestGb < $1.smallestGb }
            // A model for images is offered, never the suggestion while a text model fits.
            let text = fitting.filter { !$0.tags.contains("vision") }
            if let i = LocalPath.defaultPick(
                text.map(\.smallestGb), budgetMb: overview.machine.budgetMb)
            {
                return text[i].id
            }
            return fitting.first?.id
        }

        /// Nothing in the list can be chosen: the sentence shown in its place.
        public var nothingFits: String? {
            guard let overview, phase == .ready, !rows.contains(where: \.isSelectable) else {
                return nil
            }
            let budget = OnboardingFormat.memory(mib: overview.machine.budgetMb)
            return "No suggested model fits in \(budget). A cloud key or a server on another "
                + "machine will work."
        }

        /// What Continue would use, if anything.
        public var choice: Choice? {
            guard let selection else { return nil }
            if selection == LocalPath.otherID {
                let spec = other.trimmingCharacters(in: .whitespacesAndNewlines)
                return spec.isEmpty ? nil : .pull(spec: spec, row: nil)
            }
            guard let row = rows.first(where: { $0.id == selection }), row.isSelectable else {
                return nil
            }
            if let model = row.model { return .model(model) }
            return .pull(spec: row.id, row: row.id)
        }

        /// Continue applies: a model is chosen, and it is not waiting behind another
        /// download (one at a time).
        public var canContinue: Bool {
            guard let choice else { return false }
            guard case .pull(let spec, _) = choice, let download, download.phase.isActive else {
                return true
            }
            return download.spec == .pull(spec: spec)
        }

        /// The row's "Download" button applies: a catalog model not yet here, while no
        /// download runs.
        public func canDownload(_ row: Row) -> Bool {
            row.isSelectable && row.model == nil && download?.phase.isActive != true
                && download?.row != row.id
        }

        // MARK: What the user does

        /// Read `models.overview`, unless it was read already.
        public func load() async {
            guard phase == .idle else { return }
            await checkAgain()
        }

        /// "Check again": read `models.overview` again.
        public func checkAgain() async {
            phase = .looking
            do {
                overview = try await ctx.client.modelsOverview()
                phase = .ready
                let keep =
                    selection == LocalPath.otherID
                    || rows.contains { $0.id == selection && $0.isSelectable }
                if !keep { selection = suggestedID }
            } catch {
                phase = .failed(OnboardingContext.describe(error))
            }
        }

        public func select(_ id: String) {
            guard
                id == LocalPath.otherID || rows.contains(where: { $0.id == id && $0.isSelectable })
            else { return }
            selection = id
        }

        public func setOther(_ text: String) {
            other = text
            selection = LocalPath.otherID
        }

        /// "How to install": the command goes to the clipboard.
        public func copyInstallCommand() {
            ctx.env.clipboard.copy(LocalPath.installCommand)
            installCommandCopied = true
        }

        /// "Locate…": use this llama-server (`local.server_binary`), then look again.
        public func locate(_ path: String) async {
            error = nil
            do {
                try await ctx.client.setSetting("local.server_binary", .string(path))
            } catch {
                self.error = OnboardingContext.describe(error)
                return
            }
            await checkAgain()
        }

        /// "Choose a file…" in the Other row picked a `.gguf` file: add it to config.toml
        /// (`models.add_file`), look at this computer again for its size and fit, and make
        /// it the choice. A failure shows the host's words.
        public func addFile(_ path: String) async {
            guard !adding else { return }
            error = nil
            adding = true
            defer { adding = false }
            let id: String
            do {
                id = try await ctx.client.addModelFile(path)
            } catch {
                self.error = OnboardingContext.describe(error)
                return
            }
            await checkAgain()
            select(id)
        }

        /// The row's "Download": start at once, without Continue.
        public func download(_ id: String) async {
            guard let row = rows.first(where: { $0.id == id }), canDownload(row) else { return }
            selection = id
            do {
                try await start(spec: row.id, row: row.id, committed: false)
            } catch {
                self.error = OnboardingContext.describe(error)
            }
        }

        /// A button of the download row.
        public func perform(_ action: DownloadAction) async {
            guard let download else { return }
            error = nil
            switch action {
            case .pause:
                guard case .downloading = download.phase, let job = download.job else { return }
                self.download?.stopping = .pause
                await cancel(job)
            case .cancel:
                switch download.phase {
                case .downloading:
                    guard let job = download.job else { return }
                    self.download?.stopping = .cancel
                    await cancel(job)
                case .paused:
                    // The job has stopped already; the row goes away.
                    forget()
                case .verifying, .failed, .finished, .cancelled:
                    return
                }
            case .resume, .retry:
                guard download.actions.contains(action) else { return }
                do {
                    try await restart()
                } catch {
                    self.error = OnboardingContext.describe(error)
                }
            case .remove:
                guard download.actions.contains(action) else { return }
                forget()
            }
        }

        // MARK: Continue

        /// Continue on this path: use a model that is here (returns it), or start the
        /// chosen download and go on while it runs (returns nil; its model becomes the
        /// default when it finishes).
        func commit() async throws -> String? {
            guard let choice else { return nil }
            switch choice {
            case .model(let model):
                uncommit()
                try await ctx.client.setSetting("default_model", .string(model))
                return model
            case .pull(let spec, let row):
                if let d = download, d.spec == .pull(spec: spec) {
                    switch d.phase {
                    case .finished(_, let model?):
                        try await ctx.client.setSetting("default_model", .string(model))
                        return model
                    case .downloading, .verifying:
                        download?.committed = true
                        return nil
                    case .paused, .failed:
                        download?.committed = true
                        try await restart()
                        return nil
                    case .finished, .cancelled:
                        break
                    }
                }
                try await start(spec: spec, row: row, committed: true)
                return nil
            }
        }

        /// Another choice was saved: the download, if any, does not become the default.
        func uncommit() {
            download?.committed = false
        }

        // MARK: Jobs

        private func start(spec: String, row: String?, committed: Bool) async throws {
            let jobSpec = JobSpec.pull(spec: spec)
            if let old = download?.job { ctx.jobs.forget(old) }
            download = Download(spec: jobSpec, row: row, name: spec, committed: committed)
            do {
                try await run(jobSpec)
            } catch {
                download = nil
                throw error
            }
        }

        /// Start the download's spec again: the host resumes from the part it kept.
        private func restart() async throws {
            guard let d = download else { return }
            download?.stopping = nil
            if case .paused(let done, let total) = d.phase {
                download?.phase = .downloading(done: done, total: total)
            } else {
                download?.phase = .downloading(done: 0, total: 0)
            }
            do {
                try await run(d.spec)
            } catch {
                download?.phase = d.phase
                throw error
            }
        }

        private func run(_ spec: JobSpec) async throws {
            generation += 1
            let current = generation
            try await ctx.jobs.start(spec) { [weak self] job in
                self?.update(job, generation: current)
            }
        }

        private func cancel(_ job: JobID) async {
            do {
                try await ctx.jobs.cancel(job)
            } catch {
                download?.stopping = nil
                self.error = OnboardingContext.describe(error)
            }
        }

        private func forget() {
            if let job = download?.job { ctx.jobs.forget(job) }
            generation += 1
            download = nil
        }

        private func update(_ job: Job, generation current: Int) {
            guard current == generation, var d = download else { return }
            d.update(job)
            switch d.phase {
            case .cancelled:
                ctx.jobs.forget(job.id)
                download = nil
            case .finished(_, let model):
                ctx.jobs.forget(job.id)
                download = d
                if let model {
                    if let row = d.row { pulled[row] = model }
                    if d.committed { onCommittedModel?(model) }
                } else {
                    // Fetched, but not added to config.toml: the host says why.
                    error = job.message ?? job.title
                }
            case .failed, .paused:
                ctx.jobs.forget(job.id)
                download = d
            case .downloading, .verifying:
                download = d
            }
        }

        // MARK: The rules of low-core

        /// A quick guess before the model's header is read: the smallest file plus room for
        /// a modest context. (`CatalogModel::likely_fits`)
        public nonisolated static func likelyFits(gb: Double, budgetMb: Int) -> Bool {
            need(gb: gb) <= budgetMb
        }

        /// What a file of `gb` (10^9 bytes) needs, in MiB, by the quick guess.
        public nonisolated static func need(gb: Double) -> Int {
            Int((gb * 1e9 / (1024 * 1024) + 1536).rounded(.up))
        }

        /// The same for a file of `bytes`.
        public nonisolated static func need(bytes: Int) -> Int {
            need(gb: Double(bytes) / 1e9)
        }

        /// The suggested default among models that fit, smallest first: the largest that
        /// leaves about 40 % of memory for context and the rest of the machine, else the
        /// smallest. (`low_core::setup::default_pick`)
        public nonisolated static func defaultPick(_ sizesGb: [Double], budgetMb: Int) -> Int? {
            let room = Double(budgetMb) * 0.6 * 1024 * 1024 / 1e9
            return sizesGb.lastIndex { $0 <= room } ?? (sizesGb.isEmpty ? nil : 0)
        }

        /// Why a model does not fit: "Needs 14.6 GB; this computer has 10.6 GB for models."
        public nonisolated static func tooBig(needMb: Int, budgetMb: Int) -> String {
            "Needs \(OnboardingFormat.memory(mib: needMb)); this computer has "
                + "\(OnboardingFormat.memory(mib: budgetMb)) for models."
        }
    }
}
