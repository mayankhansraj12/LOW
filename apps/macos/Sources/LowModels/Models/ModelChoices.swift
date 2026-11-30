import Foundation
import LowClient
import LowProtocol
import Observation

/// Every model the user can choose (`models.list`): the one list behind the composer's
/// model picker, the sidebar foot and Settings › Default model. Asking is cheap and starts
/// no server, so the app asks once when it connects, and again after a `server` or
/// `models_changed` event, a job's end, and `settings.set default_model`.
///
/// The app holds the list and gives it every host event; the composers, the jobs and the
/// settings of the same environment find it with `of(_:client:)`.
@MainActor @Observable public final class ModelChoices: AppPart {
    /// As the host listed them, rows of a group together.
    public private(set) var rows: [ModelChoice] = [] {
        didSet { noteLoads() }
    }
    /// When each local model that is loading was first seen loading, by its id in
    /// config.toml: the load sequence counts the time so far from it.
    public private(set) var loadingSince: [String: Date] = [:]
    /// A list has arrived.
    public private(set) var isLoaded = false
    /// Why the last ask failed.
    public private(set) var problem: String?

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let clock: any WallClock
    @ObservationIgnored private var refreshing: Task<Void, Never>?
    @ObservationIgnored private var askAgain = false
    /// Jobs seen finished, so a job's end asks once.
    @ObservationIgnored private var finished: Set<JobID> = []

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        clock = env.clock
        Self.register(self, for: env)
    }

    // MARK: The list of an environment

    private final class Entry {
        weak var info: HostInfo?
        weak var list: ModelChoices?
        init(_ info: HostInfo, _ list: ModelChoices) {
            self.info = info
            self.list = list
        }
    }

    private static var lists: [ObjectIdentifier: Entry] = [:]

    private static func register(_ list: ModelChoices, for env: AppEnvironment) {
        lists = lists.filter { $0.value.list != nil && $0.value.info != nil }
        lists[ObjectIdentifier(env.info)] = Entry(env.info, list)
    }

    /// The list of the app that has this environment, or a new one when there is none (a
    /// part made on its own, in a test).
    public static func of(_ env: AppEnvironment, client: any LowClient) -> ModelChoices {
        if let entry = lists[ObjectIdentifier(env.info)], entry.info === env.info,
            let list = entry.list
        {
            return list
        }
        return ModelChoices(client: client, env: env)
    }

    // MARK: Asking

    /// Ask for the list now; calls made while one is in flight share one more.
    public func load() async {
        await refresh().value
    }

    /// The ask in flight, or a new one.
    @discardableResult
    public func refresh() -> Task<Void, Never> {
        if let refreshing {
            askAgain = true
            return refreshing
        }
        let task = Task {
            repeat {
                askAgain = false
                do {
                    let fresh = try await client.modelsList()
                    if fresh != rows { rows = fresh }
                    isLoaded = true
                    problem = nil
                } catch {
                    problem = "\(error)"
                }
            } while askAgain
            refreshing = nil
        }
        refreshing = task
        return task
    }

    /// Wait until no list is being asked for (for tests).
    public func settle() async {
        while let refreshing { await refreshing.value }
    }

    public func apply(_ event: HostEvent) {
        switch event {
        case .app(.modelsChanged):
            refresh()
        case .app(.server(let model, let state)):
            // Shown at once; the list may say more (the fit), so ask too.
            setState(state, of: model)
            refresh()
        case .job(let job) where job.state.isFinished:
            if finished.insert(job.id).inserted { refresh() }
        case .reconnected:
            refresh()
        default:
            break
        }
    }

    /// Keep `loadingSince` to the models loading now.
    private func noteLoads() {
        var next: [String: Date] = [:]
        for row in rows {
            guard case .loading? = row.state, let id = row.localID else { continue }
            next[id] = loadingSince[id] ?? clock.now()
        }
        if next != loadingSince { loadingSince = next }
    }

    private func setState(_ state: LocalState, of local: String) {
        guard let i = rows.firstIndex(where: { $0.localID == local }), rows[i].state != state
        else { return }
        rows[i].state = state
    }

    // MARK: Reading

    /// A row by its `provider/model`.
    public func row(_ id: String) -> ModelChoice? {
        rows.first { $0.id == id }
    }

    /// The local models, in config order.
    public var local: [ModelChoice] { rows.filter { $0.source == .local } }

    /// A local model's server as the host knows it now, by its id in config.toml.
    public func state(ofLocal id: String) -> LocalState? {
        rows.first { $0.localID == id }?.state
    }

    /// The rows by their heading, in the order the host listed the headings.
    public var groups: [ModelGroup] { ModelGroup.of(rows) }

    /// The composer's model picker (plan-frontier 5.4): `PickerRow.rows` of this list.
    public func pickerRows(recents: [String], filter: String = "") -> [PickerRow] {
        PickerRow.rows(rows, recents: recents, filter: filter)
    }
}

/// A row of the composer's model picker (plan-frontier 5.4, 5.17): the place icon, the
/// name, a state or fit chip, and the host's hint ("$4 / $20", "Plan", "Local · 118
/// tok/s").
public struct PickerRow: Hashable, Sendable, Identifiable {
    /// `provider/model`.
    public var id: String
    public var name: String
    /// Its heading in the list: "Local models", "Anthropic".
    public var group: String
    /// Where it runs: the place icon.
    public var place: ModelPlace
    /// A local model's state, or its fit while stopped (`ModelChoice.stateWord`); `nil`
    /// for any other.
    public var chip: String?
    /// The host's hint (`ModelRow.hint`).
    public var hint: String?
    /// One of the recent models, which come first.
    public var isRecent: Bool

    public init(_ row: ModelChoice, isRecent: Bool) {
        id = row.id
        name = row.name
        group = row.group
        place = row.source == .local ? .computer : ModelPlace.of(row.id)
        chip = row.stateWord
        hint = row.hint
        self.isRecent = isRecent
    }

    /// The picker's rows: the recent models first, most recent first, then the others in
    /// the host's order. With a filter, the rows whose name, id or heading it matches
    /// (`Fuzzy`), the best first and, among equals, in that order.
    public static func rows(_ rows: [ModelChoice], recents: [String], filter: String)
        -> [PickerRow]
    {
        var ordered: [PickerRow] = []
        for id in recents {
            if let row = rows.first(where: { $0.id == id }),
                !ordered.contains(where: { $0.id == id })
            {
                ordered.append(PickerRow(row, isRecent: true))
            }
        }
        for row in rows where !ordered.contains(where: { $0.id == row.id }) {
            ordered.append(PickerRow(row, isRecent: false))
        }
        let query = filter.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return ordered }
        return Fuzzy.rank(query, ordered) { "\($0.name) \($0.id) \($0.group)" }.map(\.item)
    }
}

/// The rows listed under one heading: "Local models", "ChatGPT plan · ada@example.com",
/// "Anthropic", a server's id.
public struct ModelGroup: Hashable, Sendable, Identifiable {
    public var title: String
    public var rows: [ModelChoice]

    public var id: String { title }

    public init(title: String, rows: [ModelChoice]) {
        self.title = title
        self.rows = rows
    }

    /// The groups of `rows`, each where its first row is.
    public static func of(_ rows: [ModelChoice]) -> [ModelGroup] {
        var groups: [ModelGroup] = []
        for row in rows {
            if let i = groups.firstIndex(where: { $0.title == row.group }) {
                groups[i].rows.append(row)
            } else {
                groups.append(ModelGroup(title: row.group, rows: [row]))
            }
        }
        return groups
    }
}

extension ModelChoice {
    /// A local model's id in config.toml (`granite-4.2-3b`); `nil` for any other.
    public var localID: String? {
        guard source == .local || provider == "local" else { return nil }
        return ModelRef(id)?.model ?? id
    }

    /// The word for a local model's state at the right of a picker's row: "Ready",
    /// "Loading", "Could not load", or, while it is stopped, its fit when it does not fit
    /// well ("Tight", "Too big"), else "Stopped". `nil` for a model that is not local.
    public var stateWord: String? {
        guard localID != nil else { return nil }
        switch state {
        case .ready?: return "Ready"
        case .loading?: return "Loading"
        case .failed?: return "Could not load"
        case .stopped?, .unknown?, nil:
            switch fit {
            case .tight?: return "Tight"
            case .noFit?: return "Too big"
            case .fits?, .unknown?, nil: return "Stopped"
            }
        }
    }
}
