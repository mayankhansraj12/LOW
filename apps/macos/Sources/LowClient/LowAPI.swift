import Foundation
import LowProtocol

// Typed wrappers for every method. Models call these, never `call(_:_:as:timeout:)` with a
// string, so a renamed method or field fails to compile instead of failing at run time.

extension LowClient {
    // MARK: Host

    public func hello(client: ClientInfo) async throws -> Hello {
        try await call(RPC.Hello.self, HelloParams(client: client))
    }

    public func shutdown() async throws {
        _ = try await call(RPC.Shutdown.self)
    }

    public func setVisible(_ visible: Bool) async throws {
        _ = try await call(RPC.UIVisible.self, VisibleParams(visible: visible))
    }

    // MARK: Projects and saved sessions

    public func projects() async throws -> [Project] {
        try await call(RPC.ProjectsList.self).projects
    }

    public func addProject(path: String) async throws -> Project {
        try await call(RPC.ProjectsAdd.self, PathParams(path: path))
    }

    public func removeProject(_ id: ProjectID) async throws {
        _ = try await call(RPC.ProjectsRemove.self, ProjectRef(id: id))
    }

    public func updateProject(_ update: ProjectUpdate) async throws -> Project {
        try await call(RPC.ProjectsUpdate.self, update)
    }

    /// "Locate…": the project's folder moved to `path`; its sessions and settings go with it.
    public func relocateProject(_ id: ProjectID, to path: String) async throws -> Project {
        try await call(RPC.ProjectsUpdate.self, ProjectUpdate(id: id, path: path))
    }

    public func sessions(in project: ProjectID, archived: Bool = false) async throws
        -> [SessionRow]
    {
        let query = SessionsQuery(project: project, archived: archived ? true : nil)
        return try await call(RPC.SessionsList.self, query).sessions
    }

    public func renameSession(_ id: SessionID, in project: ProjectID, to title: String)
        async throws
    {
        let params = SessionRename(project: project, id: id, title: title)
        _ = try await call(RPC.SessionsRename.self, params)
    }

    public func archiveSession(_ id: SessionID, in project: ProjectID, archived: Bool = true)
        async throws
    {
        let params = SessionArchive(project: project, id: id, archived: archived)
        _ = try await call(RPC.SessionsArchive.self, params)
    }

    // MARK: Open sessions

    public func openSession(_ request: OpenSession) async throws -> SessionOpened {
        try await call(RPC.SessionOpen.self, request)
    }

    public func closeSession(_ id: SessionID) async throws {
        _ = try await call(RPC.SessionClose.self, SessionRef(id: id))
    }

    public func attach(_ id: SessionID, window: Int) async throws -> SessionState {
        try await call(RPC.SessionAttach.self, AttachParams(id: id, window: window))
    }

    public func detach(_ id: SessionID) async throws {
        _ = try await call(RPC.SessionDetach.self, SessionRef(id: id))
    }

    /// Parks an attached session (`false`) or shows it again (`true`). A parked session
    /// stays attached and gets no update until it is shown; `not_attached` when it is not.
    public func visible(_ id: SessionID, _ visible: Bool) async throws {
        _ = try await call(RPC.SessionVisible.self, SessionVisibleParams(id: id, visible: visible))
    }

    /// A sub-agent's transcript (`session.agent_attach`): a view of its own, addressed by
    /// `AgentAttached.session` from then on; `detach` that id when the sheet closes.
    public func attachAgent(_ id: SessionID, call task: String, window: Int) async throws
        -> AgentAttached
    {
        try await self.call(
            RPC.SessionAgentAttach.self, AgentAttachParams(id: id, call: task, window: window))
    }

    /// Cells with an index below `before`, at most `limit`, ascending.
    public func cells(_ id: SessionID, before: Int, limit: Int) async throws -> [Cell] {
        try await call(RPC.SessionCells.self, CellsQuery(id: id, before: before, limit: limit))
            .cells
    }

    public func cellText(_ id: SessionID, index: Int) async throws -> String {
        try await call(RPC.SessionCellText.self, CellRef(id: id, index: index)).text
    }

    public func send(_ id: SessionID, text: String) async throws -> SendResult {
        try await call(RPC.SessionSend.self, SendParams(id: id, text: text))
    }

    /// A message with images, as files on this computer (a pasted image is written to
    /// `<cache>/paste/` first). The host checks each is a PNG or JPEG of at most 5 MB.
    public func send(_ id: SessionID, text: String, images: [String]) async throws
        -> SendResult
    {
        try await call(
            RPC.SessionSend.self,
            SendParams(id: id, text: text, images: images.map { ImageRef(path: $0) }))
    }

    /// A message with staged files (`stage`), each in the form the user chose. The engine
    /// plans them again: when one can no longer go, nothing is sent and a notice says why.
    public func send(_ id: SessionID, text: String, files: [FileSend]) async throws
        -> SendResult
    {
        try await call(RPC.SessionSend.self, SendParams(id: id, text: text, files: files))
    }

    public func op(_ id: SessionID, _ op: Op) async throws {
        _ = try await call(RPC.SessionOp.self, OpParams(id: id, op: op))
    }

    public func seen(_ id: SessionID) async throws {
        _ = try await call(RPC.SessionSeen.self, SessionRef(id: id))
    }

    public func diff(_ id: SessionID, path: String) async throws -> Diff {
        try await call(RPC.SessionDiff.self, DiffQuery(id: id, path: path))
    }

    public func completeFiles(_ id: SessionID, query: String, limit: Int = 20) async throws
        -> [FileItem]
    {
        try await call(RPC.CompleteFiles.self, FilesQuery(id: id, query: query, limit: limit))
            .items
    }

    /// Turns and tool results for `#` completion; `query` is what follows the `#`.
    public func completeRefs(_ id: SessionID, query: String, limit: Int = 20) async throws
        -> [RefItem]
    {
        try await call(RPC.CompleteRefs.self, RefsQuery(id: id, query: query, limit: limit))
            .refs
    }

    // MARK: The general harness

    /// The profiles a session can run with, and `[profiles] default`.
    public func profiles() async throws -> ProfileList {
        try await call(RPC.ProfilesList.self, Empty())
    }

    /// The skills a session in `project` would offer; without one, the user's own.
    public func skills(project: ProjectID? = nil) async throws -> [SkillInfo] {
        try await call(RPC.SkillsList.self, SkillsQuery(project: project)).skills
    }

    /// A new scratch folder, added as a project flagged `scratch`.
    public func scratchProject() async throws -> Project {
        try await call(RPC.ProjectsScratch.self, Empty())
    }

    /// Fork a saved session up to `at` (all of it when `nil`); open the answer with
    /// `openSession(.resume(...))`.
    public func forkSession(_ id: SessionID, in project: ProjectID, at: ItemID? = nil)
        async throws -> SessionRow
    {
        try await call(RPC.SessionsFork.self, ForkParams(project: project, id: id, at: at))
    }

    // MARK: Terminal view

    /// `term.open`; `intro`: the view may show the terminal's launch animation.
    public func termOpen(_ id: SessionID, cols: Int, rows: Int, intro: Bool = false)
        async throws -> TermFrame
    {
        try await call(
            RPC.TermOpen.self, TermSize(id: id, cols: cols, rows: rows, intro: intro ? true : nil))
    }

    /// `term.input`: the app's page the input asked for comes back, if it asked for one.
    @discardableResult
    public func termInput(_ id: SessionID, _ input: TermInput) async throws -> SendResult? {
        try await call(RPC.TermInput.self, TermInputParams(id: id, input: input)).link
    }

    public func termResize(_ id: SessionID, cols: Int, rows: Int) async throws {
        _ = try await call(RPC.TermResize.self, TermSize(id: id, cols: cols, rows: rows))
    }

    public func termClose(_ id: SessionID) async throws {
        _ = try await call(RPC.TermClose.self, SessionRef(id: id))
    }

    // MARK: Jobs and models

    public func startJob(_ spec: JobSpec) async throws -> Job {
        try await call(RPC.JobsStart.self, JobStart(spec: spec)).job
    }

    public func cancelJob(_ id: JobID) async throws {
        _ = try await call(RPC.JobsCancel.self, JobRef(job: id))
    }

    public func jobs() async throws -> [Job] {
        try await call(RPC.JobsList.self).jobs
    }

    /// Forget a download that stopped before it finished, and delete what it fetched.
    public func discardJob(_ id: JobID) async throws {
        _ = try await call(RPC.JobsDiscard.self, JobRef(job: id))
    }

    public func modelsOverview() async throws -> ModelsOverview {
        try await call(RPC.ModelsOverview.self)
    }

    /// Every model the user can choose, grouped by source. Cheap: no server starts.
    public func modelsList() async throws -> [ModelChoice] {
        try await call(RPC.ModelsList.self).models
    }

    /// Start a local model's server, by its id in config.toml (`granite-4.2-3b`).
    public func runModel(_ model: String) async throws {
        _ = try await call(RPC.ModelsRun.self, ModelParams(model: model))
    }

    /// Stop a local model's server, or the load under way.
    public func stopModel(_ model: String) async throws {
        _ = try await call(RPC.ModelsStop.self, ModelParams(model: model))
    }

    /// Remove a local model from config.toml, and its file when `deleteFile`.
    public func deleteModel(_ id: String, deleteFile: Bool = false) async throws {
        _ = try await call(RPC.ModelsDelete.self, ModelDeleteParams(id: id, deleteFile: deleteFile))
    }

    /// Add a `.gguf` file on this computer as a local model; returns its id.
    public func addModelFile(_ path: String) async throws -> String {
        try await call(RPC.ModelsAddFile.self, PathParams(path: path)).id
    }

    /// The files a Hugging Face repository offers and how each would run here.
    public func repoFiles(_ spec: String) async throws -> RepoFiles {
        try await call(RPC.ModelsFiles.self, FilesSpec(spec: spec))
    }

    /// The last `lines` lines of a local model's server log, oldest first (at most 500).
    /// A local model's fit at a context size (and KV cache type), from its header only.
    public func modelPlan(_ model: String, ctx: Int? = nil, kv: String? = nil) async throws
        -> MemoryParts
    {
        try await call(RPC.ModelsPlan.self, PlanParams(model: model, ctx: ctx, kv: kv))
    }

    public func serverLog(_ model: String, lines: Int = 500) async throws -> [String] {
        try await call(RPC.ServerLog.self, ServerLogQuery(model: model, lines: lines)).lines
    }

    // MARK: Settings, themes, keys, rules

    public func settings() async throws -> Settings {
        try await call(RPC.SettingsGet.self)
    }

    public func setSetting(_ key: String, _ value: JSONValue) async throws {
        _ = try await call(RPC.SettingsSet.self, SettingSet(key: key, value: value))
    }

    /// Take a key of config.toml out, or a whole table (`providers.work-proxy`).
    public func unsetSetting(_ key: String) async throws {
        _ = try await call(RPC.SettingsUnset.self, KeyParams(key: key))
    }

    /// Set one `[[local.models]]` entry's `ctx` (tokens, or `"auto"`) or `kv` (`q8_0`), as
    /// the not-enough-memory remedies do; `nil` gives it its default back.
    public func setLocalModel(_ model: String, _ field: LocalModelSetting, _ value: JSONValue?)
        async throws
    {
        let key = "local.models.\(field.rawValue)"
        if let value {
            _ = try await call(
                RPC.SettingsSet.self, SettingSet(key: key, value: value, model: model))
        } else {
            _ = try await call(RPC.SettingsUnset.self, KeyParams(key: key, model: model))
        }
    }

    /// The context window of `model` on the custom server `[providers.<provider>]`, for when
    /// the server does not report it; the provider's other models keep theirs.
    public func setModelWindow(provider: String, model: String, tokens: Int) async throws {
        let key = "providers.\(provider).models.context_window"
        _ = try await call(
            RPC.SettingsSet.self,
            SettingSet(key: key, value: .number(Double(tokens)), model: model))
    }

    /// Read config.toml again; the problem when it still does not read, `nil` when it does.
    @discardableResult
    public func reloadConfig() async throws -> ConfigProblem? {
        try await call(RPC.ConfigReload.self).configProblem
    }

    public func setPrefs(theme: String? = nil, showThinking: Bool? = nil) async throws {
        let prefs = PrefsParams(theme: theme, showThinking: showThinking)
        _ = try await call(RPC.PrefsSet.self, prefs)
    }

    public func themes() async throws -> [String] {
        try await call(RPC.ThemesList.self).names
    }

    public func theme(named name: String) async throws -> Theme {
        try await call(RPC.ThemesGet.self, NameParams(name: name))
    }

    public func keyStatus() async throws -> [KeyStatus] {
        try await call(RPC.KeysStatus.self).keys
    }

    /// The key is sent once and never logged or echoed by the host.
    public func setKey(provider: String, key: String) async throws {
        _ = try await call(RPC.KeysSet.self, KeySet(provider: provider, key: key))
    }

    public func removeKey(provider: String) async throws {
        _ = try await call(RPC.KeysRemove.self, ProviderRef(provider: provider))
    }

    /// Give an action its chords in `[keys]` (`[]`: none), or its default back (`nil`).
    public func setKeymap(action: String, chords: [String]?) async throws {
        _ = try await call(RPC.KeymapSet.self, KeymapSetParams(action: action, chords: chords))
    }

    public func checkRule(_ rule: String) async throws -> RuleCheck {
        try await call(RPC.RulesCheck.self, RuleParams(rule: rule))
    }

    // MARK: MCP servers, the sandbox, updates

    /// The MCP servers config.toml names, and `project`'s. Starts nothing.
    public func mcpServers(project: ProjectID? = nil) async throws -> [McpServer] {
        try await call(RPC.McpList.self, McpListParams(project: project)).servers
    }

    /// Start a server if needed and list its tools again.
    public func refreshMcp(_ name: String, project: ProjectID? = nil) async throws -> McpServer {
        try await call(RPC.McpRefresh.self, McpServerRef(name: name, project: project))
    }

    /// The key is sent once and never logged or echoed by the host.
    public func setMcpKey(_ name: String, project: ProjectID? = nil, key: String) async throws {
        _ = try await call(RPC.McpSetKey.self, McpKeySet(name: name, project: project, key: key))
    }

    public func removeMcpKey(_ name: String, project: ProjectID? = nil) async throws {
        _ = try await call(RPC.McpRemoveKey.self, McpServerRef(name: name, project: project))
    }

    /// The Enabled toggle: config.toml for a server it names, the project's
    /// `.low/settings.local.toml` for one of `project`'s (so nothing in config.toml hides it).
    public func setMcpEnabled(_ name: String, project: ProjectID? = nil, on: Bool) async throws {
        _ = try await call(
            RPC.SettingsSet.self,
            SettingSet(key: "mcp.servers.\(name).enabled", value: .bool(on), project: project))
    }

    /// The OS sandbox's status as last checked; runs nothing.
    public func sandboxStatus() async throws -> SandboxStatus {
        try await call(RPC.SandboxStatus.self)
    }

    /// Run the sandbox's probes again.
    public func checkSandbox() async throws -> SandboxStatus {
        try await call(RPC.SandboxCheck.self)
    }

    // MARK: Allow everything

    /// What the "Allow everything in <project>?" dialog says: the confirmation, the
    /// sandbox, the rules that still ask or block. Runs nothing.
    public func allowAllInfo(project: ProjectID) async throws -> AllowAllInfo {
        try await call(RPC.PermissionsAllowAllInfo.self, ProjectParam(project: project))
    }

    /// The dialog's "Allow everything": confirm the mode for `project`. Send
    /// `Op.setMode(.allowAll)` next; this chooses nothing itself.
    public func ackAllowAll(project: ProjectID) async throws {
        _ = try await call(RPC.PermissionsAckAllowAll.self, ProjectParam(project: project))
    }

    /// "Forget confirmations": every project asks again.
    public func forgetAcks() async throws {
        _ = try await call(RPC.PermissionsForgetAcks.self)
    }

    /// How many projects have their Allow everything confirmation.
    public func acksCount() async throws -> Int {
        try await call(RPC.PermissionsAcks.self).count
    }

    /// Ask LOW's releases page for the latest version (one request).
    public func checkUpdates() async throws -> UpdateInfo {
        try await call(RPC.AppCheckUpdates.self)
    }

    /// "Restart now": the update a finished `update` job got ready is put in place once the
    /// app quits, and LOW opens again. `bad_params` while no update is ready.
    public func updateRestart() async throws {
        _ = try await call(RPC.AppUpdateRestart.self)
    }

    /// Start getting the latest LOW ready (an `update` job).
    public func startUpdate() async throws -> Job {
        try await startJob(.update)
    }

    /// What `low doctor` prints, for "Copy diagnostics" (up to 90 s). `unsupported` from an
    /// older host.
    public func diagnostics() async throws -> String {
        try await call(RPC.AppDiagnostics.self).text
    }

    // MARK: Usage history

    public func usageSummary(_ query: UsageQuery) async throws -> UsageSummary {
        try await call(RPC.UsageSummary.self, query)
    }

    public func usageRecords(_ query: UsageRecordsQuery) async throws -> UsagePage {
        try await call(RPC.UsageRecords.self, query)
    }

    /// Write `query`'s rows or records to `path` (chosen in a save dialog).
    public func exportUsage(
        _ query: UsageQuery, what: ExportWhat, format: ExportFormat, to path: String
    ) async throws -> UsageExported {
        let params = UsageExportParams(query: query, what: what, format: format, path: path)
        return try await call(RPC.UsageExport.self, params)
    }

    public func usagePrices() async throws -> PriceList {
        try await call(RPC.UsagePrices.self)
    }

    /// "Check for latest prices": `notConfigured`, `offline` or `invalid` on failure.
    public func updatePrices() async throws -> PricesUpdated {
        try await call(RPC.UsageUpdatePrices.self)
    }

    /// Start reading older sessions' usage into the history (a `usage_import` job).
    public func importUsage() async throws -> Job {
        try await startJob(.usageImport)
    }

    // MARK: Attached files

    /// Copy files into the store and read them; each answers its file or why it was
    /// refused. `attach.progress` events come meanwhile, by `token`.
    public func stage(_ files: [StageFile]) async throws -> [StageOutcome] {
        try await call(RPC.AttachStage.self, StageParams(files: files)).files
    }

    /// A stored file again ("Attach again").
    public func attachAgain(blob: String) async throws -> StagedFile {
        try await call(RPC.AttachAgain.self, BlobParams(blob: blob))
    }

    /// How each file would go to the session's model (or `model` before a session is
    /// open), and what the tray costs.
    public func plan(_ id: SessionID?, model: String? = nil, files: [FileSend]) async throws
        -> AttachPlanned
    {
        try await call(RPC.AttachPlan.self, AttachPlanParams(id: id, model: model, files: files))
    }

    /// A path to a stored file under `name`, for Quick Look.
    public func previewPath(blob: String, name: String) async throws -> String {
        try await call(RPC.AttachPreview.self, PreviewParams(blob: blob, name: name)).path
    }

    /// What the model was given of some pages or lines of a file.
    public func fileText(
        blob: String, pages: ClosedRange<Int>? = nil, lines: ClosedRange<Int>? = nil
    ) async throws -> AttachTextPart {
        try await call(RPC.AttachText.self, TextParams(blob: blob, pages: pages, lines: lines))
    }

    /// A PDF page drawn within `edge` px; `unsupported` from a host without the renderer.
    public func page(blob: String, page: Int, edge: Int) async throws -> String {
        try await call(RPC.AttachPage.self, PageParams(blob: blob, page: page, edge: edge)).path
    }

    /// "Remove from LOW…".
    public func removeFile(blob: String) async throws {
        _ = try await call(RPC.AttachRemove.self, BlobParams(blob: blob))
    }

    public func attachUsage() async throws -> AttachUsage {
        try await call(RPC.AttachUsageQuery.self)
    }

    /// "Clean up…": remove the stored files no chat uses.
    public func sweepFiles() async throws -> AttachSwept {
        try await call(RPC.AttachSweep.self)
    }
}
