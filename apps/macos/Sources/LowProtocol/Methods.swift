import Foundation

/// A method of the protocol: its name, params, result and how long a call may take.
public protocol RPCMethod: Sendable {
    associatedtype Params: Codable & Sendable
    associatedtype Result: Codable & Sendable
    static var name: String { get }
    static var timeout: Duration { get }
}

extension RPCMethod {
    /// Requests time out after 10 s unless the method says otherwise.
    public static var timeout: Duration { .seconds(10) }
}

/// Every method of protocol 1, one type each: `client.call(RPC.SessionAttach.self, ...)`.
public enum RPC {
    public enum Hello: RPCMethod {
        public typealias Params = HelloParams
        public typealias Result = LowProtocol.Hello
        public static let name = "hello"
    }

    public enum Shutdown: RPCMethod {
        public typealias Params = Empty
        public typealias Result = Empty
        public static let name = "shutdown"
    }

    /// While hidden, the host sends no `session.update` and no `term.frame`.
    public enum UIVisible: RPCMethod {
        public typealias Params = VisibleParams
        public typealias Result = Empty
        public static let name = "ui.visible"
    }

    public enum ProjectsList: RPCMethod {
        public typealias Params = Empty
        public typealias Result = ProjectList
        public static let name = "projects.list"
    }

    public enum ProjectsAdd: RPCMethod {
        public typealias Params = PathParams
        public typealias Result = Project
        public static let name = "projects.add"
    }

    public enum ProjectsRemove: RPCMethod {
        public typealias Params = ProjectRef
        public typealias Result = Empty
        public static let name = "projects.remove"
    }

    public enum ProjectsUpdate: RPCMethod {
        public typealias Params = ProjectUpdate
        public typealias Result = Project
        public static let name = "projects.update"
    }

    public enum SessionsList: RPCMethod {
        public typealias Params = SessionsQuery
        public typealias Result = SessionList
        public static let name = "sessions.list"
    }

    public enum SessionsRename: RPCMethod {
        public typealias Params = SessionRename
        public typealias Result = Empty
        public static let name = "sessions.rename"
    }

    public enum SessionsArchive: RPCMethod {
        public typealias Params = SessionArchive
        public typealias Result = Empty
        public static let name = "sessions.archive"
    }

    /// The new session; open it with `session.open`. 60 s: it copies the log.
    public enum SessionsFork: RPCMethod {
        public typealias Params = ForkParams
        public typealias Result = SessionRow
        public static let name = "sessions.fork"
        public static var timeout: Duration { .seconds(60) }
    }

    public enum ProjectsScratch: RPCMethod {
        public typealias Params = Empty
        public typealias Result = Project
        public static let name = "projects.scratch"
    }

    public enum ProfilesList: RPCMethod {
        public typealias Params = Empty
        public typealias Result = ProfileList
        public static let name = "profiles.list"
    }

    public enum SkillsList: RPCMethod {
        public typealias Params = SkillsQuery
        public typealias Result = SkillList
        public static let name = "skills.list"
    }

    public enum CompleteRefs: RPCMethod {
        public typealias Params = RefsQuery
        public typealias Result = RefList
        public static let name = "complete.refs"
    }

    public enum ModelsPlan: RPCMethod {
        public typealias Params = PlanParams
        public typealias Result = MemoryParts
        public static let name = "models.plan"
    }

    /// 180 s: opening may ask a provider or server about the model, and resuming reads
    /// the log. It never waits for a local model to load.
    public enum SessionOpen: RPCMethod {
        public typealias Params = OpenSession
        public typealias Result = SessionOpened
        public static let name = "session.open"
        public static var timeout: Duration { .seconds(180) }
    }

    public enum SessionClose: RPCMethod {
        public typealias Params = SessionRef
        public typealias Result = Empty
        public static let name = "session.close"
    }

    public enum SessionAttach: RPCMethod {
        public typealias Params = AttachParams
        public typealias Result = SessionState
        public static let name = "session.attach"
    }

    public enum SessionDetach: RPCMethod {
        public typealias Params = SessionRef
        public typealias Result = Empty
        public static let name = "session.detach"
    }

    /// Parks an attached session (`visible` false): it stays attached and the host sends it
    /// no update until it is shown again, then one with what changed meanwhile.
    public enum SessionVisible: RPCMethod {
        public typealias Params = SessionVisibleParams
        public typealias Result = Empty
        public static let name = "session.visible"
    }

    public enum SessionCells: RPCMethod {
        public typealias Params = CellsQuery
        public typealias Result = CellList
        public static let name = "session.cells"
    }

    public enum SessionCellText: RPCMethod {
        public typealias Params = CellRef
        public typealias Result = CellText
        public static let name = "session.cell_text"
    }

    public enum SessionSend: RPCMethod {
        public typealias Params = SendParams
        public typealias Result = SendResult
        public static let name = "session.send"
    }

    public enum SessionOp: RPCMethod {
        public typealias Params = OpParams
        public typealias Result = Empty
        public static let name = "session.op"
    }

    public enum SessionSeen: RPCMethod {
        public typealias Params = SessionRef
        public typealias Result = Empty
        public static let name = "session.seen"
    }

    public enum SessionDiff: RPCMethod {
        public typealias Params = DiffQuery
        public typealias Result = Diff
        public static let name = "session.diff"
    }

    /// One sub-agent in full (9.10): the host's steps for a live one, its log read for a
    /// finished one; `bad_params` for a call that is no sub-agent of the session.
    public enum SessionAgent: RPCMethod {
        public typealias Params = AgentQuery
        public typealias Result = AgentDetail
        public static let name = "session.agent"
    }

    /// A sub-agent's transcript as a view of its own, by its session id (7.3): live from its
    /// engine, or read from its log. Attaching again replaces the view; `bad_params` for a
    /// call that is no sub-agent of the session.
    public enum SessionAgentAttach: RPCMethod {
        public typealias Params = AgentAttachParams
        public typealias Result = AgentAttached
        public static let name = "session.agent_attach"
    }

    /// Some of what a background command printed, read from its log: at most 64 KB that
    /// end at `before` (the end without it); `bad_params` for an id that is no background
    /// command of the session. Ask again only when an update changed its counters.
    public enum SessionProcessOutput: RPCMethod {
        public typealias Params = ProcessOutputQuery
        public typealias Result = ProcessOutput
        public static let name = "session.process_output"
    }

    public enum CompleteFiles: RPCMethod {
        public typealias Params = FilesQuery
        public typealias Result = FileList
        public static let name = "complete.files"
    }

    public enum TermOpen: RPCMethod {
        public typealias Params = TermSize
        public typealias Result = TermFrame
        public static let name = "term.open"
    }

    public enum TermInput: RPCMethod {
        public typealias Params = TermInputParams
        public typealias Result = TermInputResult
        public static let name = "term.input"
    }

    public enum TermResize: RPCMethod {
        public typealias Params = TermSize
        public typealias Result = Empty
        public static let name = "term.resize"
    }

    public enum TermClose: RPCMethod {
        public typealias Params = SessionRef
        public typealias Result = Empty
        public static let name = "term.close"
    }

    public enum JobsStart: RPCMethod {
        public typealias Params = JobStart
        public typealias Result = JobStarted
        public static let name = "jobs.start"
    }

    public enum JobsCancel: RPCMethod {
        public typealias Params = JobRef
        public typealias Result = Empty
        public static let name = "jobs.cancel"
    }

    public enum JobsList: RPCMethod {
        public typealias Params = Empty
        public typealias Result = JobList
        public static let name = "jobs.list"
    }

    /// Forget a download that stopped before it finished, and delete what it fetched.
    public enum JobsDiscard: RPCMethod {
        public typealias Params = JobRef
        public typealias Result = Empty
        public static let name = "jobs.discard"
    }

    public enum ModelsOverview: RPCMethod {
        public typealias Params = Empty
        public typealias Result = LowProtocol.ModelsOverview
        public static let name = "models.overview"
    }

    /// Every model the user can choose, grouped by source. Cheap; starts no server.
    public enum ModelsList: RPCMethod {
        public typealias Params = Empty
        public typealias Result = ModelChoiceList
        public static let name = "models.list"
    }

    /// Start a local model's server; answers once the load has started.
    public enum ModelsRun: RPCMethod {
        public typealias Params = ModelParams
        public typealias Result = Empty
        public static let name = "models.run"
    }

    /// Stop a local model's server, or its load.
    public enum ModelsStop: RPCMethod {
        public typealias Params = ModelParams
        public typealias Result = Empty
        public static let name = "models.stop"
    }

    /// Remove a local model from config.toml, and its file when asked.
    public enum ModelsDelete: RPCMethod {
        public typealias Params = ModelDeleteParams
        public typealias Result = Empty
        public static let name = "models.delete"
    }

    /// Add a `.gguf` file on this computer to config.toml's `[[local.models]]`.
    public enum ModelsAddFile: RPCMethod {
        public typealias Params = PathParams
        public typealias Result = ModelAdded
        public static let name = "models.add_file"
    }

    /// A Hugging Face repository's files, and how each would run here. It reads the
    /// network and each file's header, so it may take a while.
    public enum ModelsFiles: RPCMethod {
        public typealias Params = FilesSpec
        public typealias Result = RepoFiles
        public static let name = "models.files"
        public static var timeout: Duration { .seconds(60) }
    }

    /// The last lines of a local model's server log, oldest first.
    public enum ServerLog: RPCMethod {
        public typealias Params = ServerLogQuery
        public typealias Result = LowProtocol.ServerLog
        public static let name = "server.log"
    }

    public enum SettingsGet: RPCMethod {
        public typealias Params = Empty
        public typealias Result = Settings
        public static let name = "settings.get"
    }

    public enum SettingsSet: RPCMethod {
        public typealias Params = SettingSet
        public typealias Result = Empty
        public static let name = "settings.set"
    }

    /// Take a key of config.toml out, or a whole table, keeping comments and layout.
    public enum SettingsUnset: RPCMethod {
        public typealias Params = KeyParams
        public typealias Result = Empty
        public static let name = "settings.unset"
    }

    /// Read config.toml again (the config banner's Reload).
    public enum ConfigReload: RPCMethod {
        public typealias Params = Empty
        public typealias Result = ConfigReloaded
        public static let name = "config.reload"
    }

    public enum PrefsSet: RPCMethod {
        public typealias Params = PrefsParams
        public typealias Result = Empty
        public static let name = "prefs.set"
    }

    public enum ThemesList: RPCMethod {
        public typealias Params = Empty
        public typealias Result = ThemeList
        public static let name = "themes.list"
    }

    public enum ThemesGet: RPCMethod {
        public typealias Params = NameParams
        public typealias Result = Theme
        public static let name = "themes.get"
    }

    public enum KeysStatus: RPCMethod {
        public typealias Params = Empty
        public typealias Result = KeyList
        public static let name = "keys.status"
    }

    public enum KeysSet: RPCMethod {
        public typealias Params = KeySet
        public typealias Result = Empty
        public static let name = "keys.set"
    }

    public enum KeysRemove: RPCMethod {
        public typealias Params = ProviderRef
        public typealias Result = Empty
        public static let name = "keys.remove"
    }

    /// Give an action of the keyboard map its chords in `[keys]`, or its default back.
    public enum KeymapSet: RPCMethod {
        public typealias Params = KeymapSetParams
        public typealias Result = Empty
        public static let name = "keymap.set"
    }

    public enum RulesCheck: RPCMethod {
        public typealias Params = RuleParams
        public typealias Result = RuleCheck
        public static let name = "rules.check"
    }

    /// The MCP servers config.toml names, and the project's. Starts nothing.
    public enum McpList: RPCMethod {
        public typealias Params = McpListParams
        public typealias Result = McpServerList
        public static let name = "mcp.list"
    }

    /// 60 s: the server may have to start before it lists its tools.
    public enum McpRefresh: RPCMethod {
        public typealias Params = McpServerRef
        public typealias Result = McpServer
        public static let name = "mcp.refresh"
        public static var timeout: Duration { .seconds(60) }
    }

    public enum McpSetKey: RPCMethod {
        public typealias Params = McpKeySet
        public typealias Result = Empty
        public static let name = "mcp.set_key"
    }

    public enum McpRemoveKey: RPCMethod {
        public typealias Params = McpServerRef
        public typealias Result = Empty
        public static let name = "mcp.remove_key"
    }

    public enum SandboxStatus: RPCMethod {
        public typealias Params = Empty
        public typealias Result = LowProtocol.SandboxStatus
        public static let name = "sandbox.status"
    }

    /// 60 s: the probes run.
    public enum SandboxCheck: RPCMethod {
        public typealias Params = Empty
        public typealias Result = LowProtocol.SandboxStatus
        public static let name = "sandbox.check"
        public static var timeout: Duration { .seconds(60) }
    }

    /// What the "Allow everything in <project>?" dialog says; runs nothing.
    public enum PermissionsAllowAllInfo: RPCMethod {
        public typealias Params = ProjectParam
        public typealias Result = AllowAllInfo
        public static let name = "permissions.allow_all_info"
    }

    /// The dialog's "Allow everything": kept per project; it chooses nothing itself.
    public enum PermissionsAckAllowAll: RPCMethod {
        public typealias Params = ProjectParam
        public typealias Result = Empty
        public static let name = "permissions.ack_allow_all"
    }

    /// Settings › Permissions › "Forget confirmations".
    public enum PermissionsForgetAcks: RPCMethod {
        public typealias Params = Empty
        public typealias Result = Empty
        public static let name = "permissions.forget_acks"
    }

    /// How many projects have their Allow everything confirmation; runs nothing.
    public enum PermissionsAcks: RPCMethod {
        public typealias Params = Empty
        public typealias Result = AcksCount
        public static let name = "permissions.acks"
    }

    /// One request to LOW's releases page, only when the user asks.
    public enum AppCheckUpdates: RPCMethod {
        public typealias Params = Empty
        public typealias Result = UpdateInfo
        public static let name = "app.check_updates"
    }

    /// "Restart now": the client quits next (without asking again), and the update a
    /// finished `update` job got ready is put in place on the way out before LOW opens
    /// again. `bad_params` while no update is ready.
    public enum AppUpdateRestart: RPCMethod {
        public typealias Params = Empty
        public typealias Result = Empty
        public static let name = "app.update_restart"
    }

    /// 90 s: what `low doctor` prints; it may run llama-server and ask each server.
    public enum AppDiagnostics: RPCMethod {
        public typealias Params = Empty
        public typealias Result = Diagnostics
        public static let name = "app.diagnostics"
        public static var timeout: Duration { .seconds(90) }
    }

    /// Totals, rows and the chart's series of the usage history.
    public enum UsageSummary: RPCMethod {
        public typealias Params = UsageQuery
        public typealias Result = LowProtocol.UsageSummary
        public static let name = "usage.summary"
    }

    /// A page of usage records, newest first.
    public enum UsageRecords: RPCMethod {
        public typealias Params = UsageRecordsQuery
        public typealias Result = UsagePage
        public static let name = "usage.records"
    }

    /// 60 s: a year of records can be long to write.
    public enum UsageExport: RPCMethod {
        public typealias Params = UsageExportParams
        public typealias Result = UsageExported
        public static let name = "usage.export"
        public static var timeout: Duration { .seconds(60) }
    }

    public enum UsagePrices: RPCMethod {
        public typealias Params = Empty
        public typealias Result = PriceList
        public static let name = "usage.prices"
    }

    /// One request to LOW's own price table, only when the user asks (15 s on the host).
    public enum UsageUpdatePrices: RPCMethod {
        public typealias Params = Empty
        public typealias Result = PricesUpdated
        public static let name = "usage.update_prices"
        public static var timeout: Duration { .seconds(20) }
    }

    /// Copy files into the store and read them; 120 s for large PDFs.
    public enum AttachStage: RPCMethod {
        public typealias Params = StageParams
        public typealias Result = Staged
        public static let name = "attach.stage"
        public static var timeout: Duration { .seconds(120) }
    }

    /// A stored file again ("Attach again").
    public enum AttachAgain: RPCMethod {
        public typealias Params = BlobParams
        public typealias Result = StagedFile
        public static let name = "attach.again"
    }

    /// How each file would go to a session's model, and what the tray costs.
    public enum AttachPlan: RPCMethod {
        public typealias Params = AttachPlanParams
        public typealias Result = AttachPlanned
        public static let name = "attach.plan"
    }

    /// A path to a stored file under its own name, for Quick Look.
    public enum AttachPreview: RPCMethod {
        public typealias Params = PreviewParams
        public typealias Result = PathResult
        public static let name = "attach.preview"
    }

    /// What the model was given of some pages or lines.
    public enum AttachText: RPCMethod {
        public typealias Params = TextParams
        public typealias Result = AttachTextPart
        public static let name = "attach.text"
    }

    /// A PDF page drawn as an image; `unsupported` without the renderer.
    public enum AttachPage: RPCMethod {
        public typealias Params = PageParams
        public typealias Result = PathResult
        public static let name = "attach.page"
    }

    /// "Remove from LOW…".
    public enum AttachRemove: RPCMethod {
        public typealias Params = BlobParams
        public typealias Result = Empty
        public static let name = "attach.remove"
    }

    public enum AttachUsageQuery: RPCMethod {
        public typealias Params = Empty
        public typealias Result = AttachUsage
        public static let name = "attach.usage"
    }

    public enum AttachSweep: RPCMethod {
        public typealias Params = Empty
        public typealias Result = AttachSwept
        public static let name = "attach.sweep"
    }

    /// Every method, in the order of the protocol document.
    public static let all: [any RPCMethod.Type] = [
        Hello.self, Shutdown.self, UIVisible.self,
        ProjectsList.self, ProjectsAdd.self, ProjectsRemove.self, ProjectsUpdate.self,
        ProjectsScratch.self,
        SessionsList.self, SessionsRename.self, SessionsArchive.self, SessionsFork.self,
        SessionOpen.self, SessionClose.self, SessionAttach.self, SessionDetach.self,
        SessionVisible.self, SessionCells.self, SessionCellText.self, SessionSend.self,
        SessionOp.self, SessionSeen.self, SessionDiff.self, SessionAgent.self,
        SessionAgentAttach.self, SessionProcessOutput.self, CompleteFiles.self,
        CompleteRefs.self,
        ProfilesList.self, SkillsList.self,
        TermOpen.self, TermInput.self, TermResize.self, TermClose.self,
        JobsStart.self, JobsCancel.self, JobsList.self, JobsDiscard.self, ModelsOverview.self,
        ModelsList.self, ModelsRun.self, ModelsStop.self, ModelsDelete.self, ModelsAddFile.self,
        ModelsFiles.self, ModelsPlan.self, ServerLog.self,
        SettingsGet.self, SettingsSet.self, SettingsUnset.self, ConfigReload.self, PrefsSet.self,
        ThemesList.self,
        ThemesGet.self, KeysStatus.self, KeysSet.self, KeysRemove.self, KeymapSet.self,
        RulesCheck.self,
        McpList.self, McpRefresh.self, McpSetKey.self, McpRemoveKey.self,
        SandboxStatus.self, SandboxCheck.self, PermissionsAllowAllInfo.self,
        PermissionsAckAllowAll.self, PermissionsForgetAcks.self, PermissionsAcks.self,
        AppCheckUpdates.self, AppUpdateRestart.self,
        AppDiagnostics.self,
        UsageSummary.self, UsageRecords.self, UsageExport.self, UsagePrices.self,
        UsageUpdatePrices.self,
        AttachStage.self, AttachAgain.self, AttachPlan.self, AttachPreview.self,
        AttachText.self, AttachPage.self, AttachRemove.self, AttachUsageQuery.self,
        AttachSweep.self,
    ]

    /// The method with this name, if protocol 1 has it.
    public static func method(named name: String) -> (any RPCMethod.Type)? {
        all.first { $0.name == name }
    }
}
