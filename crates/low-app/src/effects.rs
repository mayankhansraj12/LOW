//! Runs the reducer's [`Effect`]s: host calls and jobs, config and keychain writes, the
//! folder picker and the clipboard. Slow work runs on the tokio runtime and reports back
//! through the [`Bus`]; what is known at once (a dialog's answer, a job's id) is returned
//! for the shell to reduce straight away, before any of that job's events.

use crate::bus::{Bus, Inbound, OpenedView};
use crate::setup::Setup;
use low_core::host::Host;
use low_core::settings::{self, KeyOrigin};
use low_types::AppEvent;
use low_types::{JobSpec, OpenSession, ProjectId, SessionId};
use low_view::AppState;
use low_view::app::settings::{
    AccountRow, Facts, KeyFrom, KeyRow, Loaded, SettingsEffect, SettingsJob, SettingsOutcome,
};
use low_view::app::{
    AppAction, Effect, HostChange, JobPurpose, ModelsAction, Notification, Outcome, UiAction,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tokio::sync::mpsc;

/// What llama-server said about this machine's devices, kept for the life of the app so
/// the model overview runs it at most every few minutes.
fn devices() -> &'static low_core::models::Devices {
    static DEVICES: OnceLock<low_core::models::Devices> = OnceLock::new();
    DEVICES.get_or_init(Default::default)
}

/// File and folder dialogs (the operating system's own in the app, a script in tests).
pub trait Picker: Send + Sync {
    fn pick_folder(&self) -> Option<PathBuf>;
    /// A `.gguf` model file.
    fn pick_model_file(&self) -> Option<PathBuf>;
    /// A program: llama-server, for onboarding's and Settings' "Locate…".
    fn pick_program(&self) -> Option<PathBuf> {
        None
    }
}

/// A picker that never picks anything (no dialogs available).
pub struct NoPicker;

impl Picker for NoPicker {
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
    fn pick_model_file(&self) -> Option<PathBuf> {
        None
    }
}

/// The operating system's notifications (ui-spec.md 6.7): the seam a notification crate
/// fills. Posting replaces what was posted about the same session; a click should bring
/// LOW to the front and dispatch `UiAction::SelectSession`.
pub trait OsNotifications {
    /// Post `n` (its `session` is the tag a later one replaces).
    fn post(&self, n: &Notification);
    /// Take back what was posted about a session.
    fn withdraw(&self, session: &SessionId);
}

/// No notifications from the operating system yet: none of the crates that post them
/// across Windows, Linux and macOS was added (see the E9 report), so only the taskbar's
/// attention request reaches the system.
pub struct NoOsNotifications;

impl OsNotifications for NoOsNotifications {
    fn post(&self, _: &Notification) {}
    fn withdraw(&self, _: &SessionId) {}
}

/// Tell the operating system: post and withdraw through `os`, and while the window is in
/// the background ask the taskbar (or the Dock) for attention once per notification.
pub fn notify(ctx: &egui::Context, n: &Notification, os: &dyn OsNotifications) {
    for id in &n.withdraw {
        os.withdraw(id);
    }
    if !n.post {
        return;
    }
    os.post(n);
    if !ctx.input(|i| i.focused) {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Informational,
        ));
    }
}

/// Opens or shows a file or folder by its full path; `Err` says why not, in words.
pub type PathFn = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// How the app opens files and folders outside LOW: the system's own opener and file
/// manager, never the web browser (which `egui`'s `open_url` uses even for a `file:`
/// address). Tests put recorders in their place ([`Executor::set_files`]).
#[derive(Clone)]
pub struct Files {
    /// A file with its default application, a folder in the file manager
    /// ([`low_core::open::open_path`]).
    pub open: PathFn,
    /// A file shown selected in the file manager, a folder opened there
    /// ([`low_core::open::reveal`]).
    pub reveal: PathFn,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            open: Arc::new(low_core::open::open_path),
            reveal: Arc::new(low_core::open::reveal),
        }
    }
}

pub struct Executor {
    host: Host,
    rt: tokio::runtime::Handle,
    bus: Bus,
    setup: Arc<Setup>,
    picker: Arc<dyn Picker>,
    /// Writes to config.toml and the keychain, one at a time and in order.
    writes: mpsc::UnboundedSender<Effect>,
    /// Opens and shows files and folders.
    files: Files,
}

impl Executor {
    pub fn new(
        host: Host,
        rt: tokio::runtime::Handle,
        bus: Bus,
        setup: Arc<Setup>,
        picker: Arc<dyn Picker>,
    ) -> Self {
        let (writes, mut rx) = mpsc::unbounded_channel::<Effect>();
        {
            let (setup, host, bus) = (setup.clone(), host.clone(), bus.clone());
            rt.spawn(async move {
                while let Some(e) = rx.recv().await {
                    let (setup, host) = (setup.clone(), host.clone());
                    let out = tokio::task::spawn_blocking(move || write(&setup, &host, e)).await;
                    if let Ok(Some(o)) = out {
                        bus.action(AppAction::Done(o));
                    }
                }
            });
        }
        Self {
            host,
            rt,
            bus,
            setup,
            picker,
            writes,
            files: Files::default(),
        }
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Open and show files and folders with `files` instead of the system's.
    pub fn set_files(&mut self, files: Files) {
        self.files = files;
    }

    /// Open a file with its default application, a folder in the file manager. `Err`:
    /// the toast ("Could not open …: …").
    pub fn open_path(&self, path: &Path) -> Result<(), String> {
        (self.files.open)(path).map_err(|e| format!("Could not open {}: {e}", path.display()))
    }

    /// Show a file selected in the file manager, or open a folder there. `Err`: the toast
    /// ("Could not show …: …").
    pub fn reveal(&self, path: &Path) -> Result<(), String> {
        (self.files.reveal)(path).map_err(|e| format!("Could not show {}: {e}", path.display()))
    }

    /// [`Executor::reveal`] for an effect ("Show in the file manager", the logs folder,
    /// config.toml): a failure is said in a notice.
    fn show(&self, path: &Path) {
        if let Err(text) = self.reveal(path) {
            self.bus.action(AppAction::Host(AppEvent::Notice {
                level: low_types::Level::Warn,
                text,
            }));
        }
    }

    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    /// Run `f` on a blocking thread and report its outcome.
    fn blocking(&self, f: impl FnOnce(&Host, &Setup) -> Outcome + Send + 'static) {
        let (host, setup, bus) = (self.host.clone(), self.setup.clone(), self.bus.clone());
        self.rt
            .spawn_blocking(move || bus.action(AppAction::Done(f(&host, &setup))));
    }

    /// Run one effect. The outcome, when there is one at once, is for the caller to reduce
    /// before anything else. `SaveState` is the shell's own and is ignored here.
    pub fn run(&self, effect: Effect, ctx: &egui::Context) -> Option<Outcome> {
        match effect {
            // The shell opens with the user's reasoning setting ([`Executor::open`]).
            Effect::Open(request) => self.open(request, low_view::UiPrefs::default().show_thinking),
            Effect::Close(id) => self.host.close(&id),
            Effect::AddProject(path) => self.blocking(move |h, _| {
                Outcome::ProjectAdded(h.add_project(&path).map_err(|e| e.to_string()))
            }),
            Effect::LoadProjects => self.blocking(|h, _| Outcome::Projects(h.projects())),
            Effect::LoadSessions(project) => self.blocking(move |h, _| {
                let list = h.sessions(&project);
                Outcome::Sessions { project, list }
            }),
            Effect::LoadArchived(project) => self.blocking(move |h, _| {
                let list = h.sessions_archived(&project);
                Outcome::Archived { project, list }
            }),
            Effect::RelocateProject { project, path } => {
                let (host, bus) = (self.host.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    let result = host.relocate_project(&project, &path).await.map(|_| ());
                    bus.action(AppAction::Done(changed(
                        HostChange::Relocate,
                        project,
                        result,
                    )));
                });
            }
            Effect::PickFolder => return Some(Outcome::FolderPicked(self.picker.pick_folder())),
            Effect::PickProjectFolder(project) => {
                return Some(Outcome::ProjectFolderPicked {
                    project,
                    path: self.picker.pick_folder(),
                });
            }
            Effect::PickModelFile => {
                return Some(Outcome::ModelFilePicked(self.picker.pick_model_file()));
            }
            Effect::LoadLocal => {
                let (setup, bus) = (self.setup.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    let info = setup.local_info().await;
                    bus.action(AppAction::Done(Outcome::Local(info)));
                });
            }
            Effect::FindKey(provider) => self.blocking(move |_, s| Outcome::KeyFound {
                provider,
                source: s.saved_key(provider),
                suggested: s.suggested_model(provider),
            }),
            Effect::FindAccount(provider) => self.blocking(move |h, s| Outcome::AccountFound {
                provider,
                account: settings::account_status(&h.config(), s.keys())
                    .into_iter()
                    .find(|(id, ..)| id == provider.id())
                    .map(|(_, account, _)| account),
            }),
            // A sign-in's page (on this computer, holding no token) or "Manage usage".
            Effect::OpenUrl(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            Effect::CheckKey { provider, key } => {
                // Reading a saved key may wait on the keychain, so it happens off this
                // thread; the reducer copes with the job finishing before it hears of it.
                self.blocking(move |h, s| {
                    let purpose = JobPurpose::KeyCheck(provider);
                    let key = key
                        .map(|k| k.trimmed().to_string())
                        .or_else(|| s.key(provider));
                    match key {
                        Some(key) => Outcome::JobStarted {
                            id: h.start_job(JobSpec::ValidateKey {
                                provider: provider.id().to_string(),
                                key,
                            }),
                            purpose,
                        },
                        None => Outcome::JobFailed {
                            purpose,
                            error: "No key is saved for this provider; paste one.".into(),
                        },
                    }
                })
            }
            Effect::StartJob { spec, purpose } => {
                let id = self.host.start_job(spec);
                return Some(Outcome::JobStarted { id, purpose });
            }
            Effect::CancelJob(id) => self.host.cancel_job(id),
            Effect::DiscardJob(id) => {
                // A running job is not discarded; onboarding asks only once it stopped.
                self.host.discard_job(id);
            }
            Effect::PickServerBinary => {
                return Some(Outcome::ServerBinaryPicked(self.picker.pick_program()));
            }
            Effect::LoadModels => self.models_overview(),
            Effect::LoadModelRows => self.blocking(|h, _| Outcome::ModelRows(h.model_rows())),
            Effect::LoadDownloads => self.blocking(|h, _| Outcome::Unfinished(h.unfinished_jobs())),
            Effect::RunModel(model) => {
                let (host, bus) = (self.host.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    let result = host.run_local(&model).await.map_err(|e| e.to_string());
                    bus.action(AppAction::Done(Outcome::Server {
                        model,
                        started: true,
                        result,
                    }));
                });
            }
            Effect::StopModel(model) => {
                let (host, bus) = (self.host.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    let result = host
                        .stop_local(&model)
                        .await
                        .map(|_| ())
                        .map_err(|e| format!("{e:#}"));
                    bus.action(AppAction::Done(Outcome::Server {
                        model,
                        started: false,
                        result,
                    }));
                });
            }
            Effect::DeleteModel(model) => {
                let (host, bus) = (self.host.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    match host.delete_model(&model, true).await {
                        Ok(()) => bus.action(AppAction::Ui(UiAction::Models(ModelsAction::Load))),
                        Err(e) => bus.action(AppAction::Host(AppEvent::Notice {
                            level: low_types::Level::Error,
                            text: format!("Could not remove {model}: {e:#}"),
                        })),
                    }
                });
            }
            Effect::ListFiles { key, spec } => {
                let (host, bus) = (self.host.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    let result = host
                        .plan_pull(&spec)
                        .await
                        .map(|p| low_core::models::repo_files(&p))
                        .map_err(|e| format!("{e:#}"));
                    bus.action(AppAction::Done(Outcome::Files { key, result }));
                });
            }
            e @ (Effect::StoreKey { .. }
            | Effect::AddProvider { .. }
            | Effect::AddLocalModel(_)
            | Effect::SetDefaultModel(_)
            | Effect::SetServerBinary(_)
            | Effect::SetDefaultMode(_)
            | Effect::SetModelWindow { .. }
            | Effect::ChangeLocalModel { .. }) => {
                let _ = self.writes.send(e);
            }
            Effect::Notify(n) => notify(ctx, &n, &NoOsNotifications),
            Effect::Copy(text) => ctx.copy_text(text),
            Effect::RenameSession { project, id, title } => self.blocking(move |h, _| {
                let result = h.rename_session(&project, &id, &title);
                changed(HostChange::Rename, project, result)
            }),
            Effect::ArchiveSession {
                project,
                id,
                archived,
            } => self.blocking(move |h, _| {
                let what = if archived {
                    HostChange::Archive
                } else {
                    HostChange::Unarchive
                };
                let result = h.archive_session(&project, &id, archived);
                changed(what, project, result)
            }),
            Effect::SetProjectFlags { project, flags } => self.blocking(move |h, _| {
                let result = h.set_project_flags(&project, flags).map(|_| ());
                changed(HostChange::Pin, project, result)
            }),
            Effect::RemoveProject(project) => self.blocking(move |h, _| {
                h.remove_project(&project);
                changed(HostChange::Remove, project, Ok(()))
            }),
            Effect::Reveal(path) => self.show(&path),
            Effect::OpenLogs => self.show(&self.host.paths().logs_dir()),
            // The host runs in this process, so its engine has no process of its own to
            // start again; there is nothing to do until one exists.
            Effect::RestartEngine => {}
            Effect::SaveState => {}
            // Whether it reads again, the host says (`AppEvent::ConfigProblem`); on the
            // writes thread, after any write still waiting.
            Effect::ReloadConfig => {
                let _ = self.writes.send(Effect::ReloadConfig);
            }
            // The shell takes these before they get here (`Shell::request`).
            Effect::Request(_) => {}
            Effect::Settings(e) => return self.settings(e),
            Effect::Mcp(e) => self.spawn(move |host| crate::fx_mcp::run(host, e)),
            Effect::Permissions(e) => self.spawn(move |host| crate::fx_permissions::run(host, e)),
            Effect::Usage(e) => self.spawn(move |host| crate::fx_usage::run(host, e)),
            // The shell takes these (`Shell::apply`, `fx_review`).
            Effect::Review(_) => {}
            Effect::Fork { project, id, at } => self.blocking(move |h, _| Outcome::Forked {
                from: id.clone(),
                result: h.fork(&project, &id, at).map_err(|e| e.to_string()),
            }),
            Effect::LoadSkills(project) => self.blocking(move |h, _| Outcome::Skills {
                skills: h.skills(project.as_ref()),
                project,
            }),
            Effect::PlanModel { model, ctx, kv } => {
                let (host, bus) = (self.host.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    let plan = host
                        .plan_local(&model, ctx, kv.as_deref())
                        .await
                        .map_err(|e| e.to_string());
                    bus.action(AppAction::Done(Outcome::ModelPlan { model, ctx, plan }));
                });
            }
            Effect::Scratch => self
                .blocking(|h, _| Outcome::Scratch(h.scratch_project().map_err(|e| e.to_string()))),
            // The terminal's settings area's own reads; this app never raises them.
            Effect::Terminal(_) => {}
        }
        None
    }

    /// Run `f` on the runtime and reduce what it gives.
    fn spawn<F>(&self, f: impl FnOnce(Host) -> F + Send + 'static)
    where
        F: std::future::Future<Output = Outcome> + Send + 'static,
    {
        let (host, bus) = (self.host.clone(), self.bus.clone());
        self.rt
            .spawn(async move { bus.action(AppAction::Done(f(host).await)) });
    }

    /// The model manager's overview, as the bridge's `models.overview` makes it.
    fn models_overview(&self) {
        let (host, bus) = (self.host.clone(), self.bus.clone());
        self.rt.spawn(async move {
            let cfg = host.config();
            let paths = host.paths().clone();
            let machine = host.machine();
            // The host's overview adds what its hub knows: sessions, memory, holder, queue.
            let overview = host
                .models_overview(machine.as_ref(), devices())
                .await
                .map(Box::new)
                .map_err(|e| e.to_string());
            bus.action(AppAction::Done(Outcome::Models {
                overview,
                default_model: cfg.default_model.clone(),
                models_dir: low_core::config::Paths::pretty(&paths.models_dir()),
            }));
        });
    }

    /// Settings' effects (ui-spec.md 6.4). Writes go one at a time, in order, with the
    /// other config writes; what is known at once (a rule's check, a chosen file, a job's
    /// id) is returned.
    fn settings(&self, e: SettingsEffect) -> Option<Outcome> {
        use SettingsEffect as E;
        let now = |o: SettingsOutcome| Some(Outcome::Settings(o));
        match e {
            E::Load => self.blocking(|h, s| {
                Outcome::Settings(SettingsOutcome::Loaded(Box::new(settings_load(h, s))))
            }),
            // It may run llama-server and ask servers for their models: off this thread.
            E::Diagnostics => {
                let (host, bus) = (self.host.clone(), self.bus.clone());
                self.rt.spawn(async move {
                    let text = low_core::diagnostics::report(host.paths(), &host.config()).await;
                    bus.action(AppAction::Done(Outcome::Settings(
                        SettingsOutcome::Diagnostics(text),
                    )));
                });
            }
            E::CheckSandbox => self.spawn(crate::fx_sandbox::check),
            E::CheckUpdates => self.spawn(|host| async move {
                Outcome::Settings(SettingsOutcome::Updates(
                    host.check_updates().await.map_err(|e| e.to_string()),
                ))
            }),
            E::LoadKeys => self.blocking(|h, s| {
                Outcome::Settings(SettingsOutcome::Keys(key_rows(
                    &h.config(),
                    s.keys(),
                    h.paths(),
                )))
            }),
            e @ (E::Set { .. }
            | E::Unset(_)
            | E::SetKeys { .. }
            | E::Prefs { .. }
            | E::SaveKey { .. }
            | E::RemoveKey(_)
            | E::SaveServer { .. }) => {
                let _ = self.writes.send(Effect::Settings(e));
            }
            E::TestKey(provider) => self.blocking(move |h, s| {
                // Reading the key may wait on the keychain; the key goes to the job only.
                let cfg = h.config();
                let kind = settings::provider_kind(&cfg, &provider);
                let env = cfg
                    .providers
                    .get(&provider)
                    .and_then(|p| p.api_key_env.clone());
                let job = SettingsJob::KeyTest(provider.clone());
                match s.keys().lookup(&provider, kind, env.as_deref()) {
                    Some((key, _)) => Outcome::Settings(SettingsOutcome::JobStarted {
                        id: h.start_job(JobSpec::ValidateKey {
                            provider,
                            key: key.expose().to_string(),
                        }),
                        job,
                    }),
                    None => Outcome::Settings(SettingsOutcome::JobFailed {
                        job,
                        error: "No key is saved for this provider.".into(),
                    }),
                }
            }),
            E::ListModels(provider) => {
                let id = self.host.start_job(JobSpec::ListModels {
                    provider: provider.clone(),
                });
                return now(SettingsOutcome::JobStarted {
                    id,
                    job: SettingsJob::ServerList(provider),
                });
            }
            E::LoadAccounts => self.blocking(|h, s| {
                Outcome::Settings(SettingsOutcome::Accounts(account_rows(
                    &h.config(),
                    s.keys(),
                )))
            }),
            E::SignIn {
                provider,
                consent,
                fresh,
            } => {
                let id = self.host.start_job(JobSpec::SignIn {
                    provider: provider.clone(),
                    consent,
                    fresh,
                });
                return now(SettingsOutcome::JobStarted {
                    id,
                    job: SettingsJob::SignIn(provider),
                });
            }
            E::SignOut(provider) => {
                let id = self.host.start_job(JobSpec::SignOut {
                    provider: provider.clone(),
                });
                return now(SettingsOutcome::JobStarted {
                    id,
                    job: SettingsJob::SignOut(provider),
                });
            }
            E::PlanModels(provider) => {
                let id = self.host.start_job(JobSpec::ListModels {
                    provider: provider.clone(),
                });
                return now(SettingsOutcome::JobStarted {
                    id,
                    job: SettingsJob::PlanModels(provider),
                });
            }
            E::StartUpdate => {
                let id = self.host.start_job(JobSpec::Update);
                return now(SettingsOutcome::JobStarted {
                    id,
                    job: SettingsJob::Update,
                });
            }
            // The shell's own: it closes the window (`Shell::restart_to_update`).
            E::Restart => {}
            E::CheckRule { list, rule } => return now(check_rule(list, rule)),
            E::PickFolder => {
                return now(SettingsOutcome::FolderPicked(self.picker.pick_folder()));
            }
            E::PickProgram => {
                return now(SettingsOutcome::ProgramPicked(self.picker.pick_program()));
            }
            E::AddProject => {
                if let Some(path) = self.picker.pick_folder() {
                    self.quietly(move |h, _| {
                        h.add_project(&path).err().map(|e| {
                            Outcome::Settings(SettingsOutcome::ProjectFailed(format!(
                                "Could not add {}: {e}",
                                path.display()
                            )))
                        })
                    });
                }
            }
            E::UpdateProject { id, flags } => self.quietly(move |h, _| {
                h.set_project_flags(&id, flags).err().map(|e| {
                    Outcome::Settings(SettingsOutcome::ProjectFailed(format!(
                        "Could not change the project: {e}"
                    )))
                })
            }),
            E::RemoveProject(id) => self.quietly(move |h, _| {
                h.remove_project(&id);
                None
            }),
            E::Reveal(path) => self.show(&path),
            // The app writes only your own settings: it never changes scope.
            E::SetIn { scope, key, .. } | E::UnsetIn { scope, key } => {
                return now(SettingsOutcome::SavedIn {
                    scope,
                    key,
                    result: Err("The app writes only your own settings.".into()),
                });
            }
        }
        None
    }

    /// [`Self::blocking`] for work that reports only when it fails.
    fn quietly(&self, f: impl FnOnce(&Host, &Setup) -> Option<Outcome> + Send + 'static) {
        let (host, setup, bus) = (self.host.clone(), self.setup.clone(), self.bus.clone());
        self.rt.spawn_blocking(move || {
            if let Some(o) = f(&host, &setup) {
                bus.action(AppAction::Done(o));
            }
        });
    }

    /// Open a session, and build its view's state from the snapshot on the runtime's
    /// blocking threads: replaying a long session takes milliseconds the window would
    /// otherwise stall for (ui-spec.md 10.2). `show_thinking`: the user's reasoning setting.
    pub fn open(&self, request: OpenSession, show_thinking: bool) {
        let host = self.host.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let failed = |error: String| {
                AppAction::Done(Outcome::OpenFailed {
                    request: request.clone(),
                    error,
                })
            };
            let handle = match host.open(request.clone()).await {
                Ok(h) => h,
                Err(low_core::host::HostError::OpenElsewhere(holder)) => {
                    return bus.action(AppAction::Done(Outcome::OpenElsewhere {
                        request: request.clone(),
                        holder,
                    }));
                }
                Err(e) => return bus.action(failed(e.to_string())),
            };
            // The view attaches on its own, so it gets a snapshot and every event after it.
            let Some((snapshot, events)) = handle.engine.attach().await else {
                return bus.action(failed("the session stopped while it opened".into()));
            };
            let built =
                tokio::task::spawn_blocking(move || AppState::new(&snapshot, show_thinking)).await;
            let Ok(state) = built else {
                return bus.action(failed("the session's view could not be built".into()));
            };
            bus.send(Inbound::Opened(Box::new(OpenedView {
                request,
                id: handle.id,
                project: handle.project,
                model: handle.model,
                engine: handle.engine,
                state,
                events,
            })));
        });
    }

    /// A sub-agent sheet's watch (ui-spec.md 6.18): `subagent::watch` with the session's
    /// engine, the sub-agent's state built on the runtime's blocking threads, and the
    /// answer sent to the session's view for its ticket (`Inbound::Agent`). A live one's
    /// events go through an [`AgentFeed`] drawn at most `stream_fps` times a second.
    pub fn watch_agent(
        &self,
        session: SessionId,
        engine: low_core::engine::EngineHandle,
        req: crate::ui::session::agent_sheet::WatchRequest,
        show_thinking: bool,
        stream_fps: u32,
    ) {
        use crate::ui::session::agent_sheet::AgentSource;
        use low_core::subagent::Watch;
        let bus = self.bus.clone();
        let rt = self.rt.clone();
        self.rt.spawn(async move {
            let build = |snapshot: Box<low_types::Snapshot>| {
                tokio::task::spawn_blocking(move || AppState::new(&snapshot, show_thinking))
            };
            let source = match low_core::subagent::watch(&engine, &req.node).await {
                Watch::Live(snapshot, events) => match build(snapshot).await {
                    Ok(state) => {
                        let feed = crate::bus::AgentFeed::start(
                            &rt,
                            bus.waker().clone(),
                            events,
                            stream_fps,
                        );
                        AgentSource::Live(Box::new(state), feed)
                    }
                    Err(_) => AgentSource::Missing,
                },
                Watch::Saved(snapshot) => match build(snapshot).await {
                    Ok(state) => AgentSource::Saved(Box::new(state)),
                    Err(_) => AgentSource::Missing,
                },
                Watch::NotStarted => AgentSource::NotStarted,
                Watch::Missing => AgentSource::Missing,
            };
            bus.send(Inbound::Agent(Box::new(crate::bus::AgentOpened {
                session,
                call: req.call,
                ticket: req.ticket,
                source,
            })));
        });
    }
}

/// The outcome of a change through the host.
fn changed(
    what: HostChange,
    project: ProjectId,
    result: Result<(), low_core::host::HostError>,
) -> Outcome {
    Outcome::Changed {
        what,
        project,
        result: result.map_err(|e| e.to_string()),
    }
}

/// Config and keychain writes (run in order, off the UI thread). The host re-reads
/// config.toml after each, so the next session uses the new settings.
fn write(setup: &Setup, host: &Host, e: Effect) -> Option<Outcome> {
    let reload =
        |r: Result<(), String>| r.and_then(|()| host.reload_config().map_err(|e| e.to_string()));
    Some(match e {
        Effect::StoreKey { provider, key } => Outcome::KeyStored(setup.store_key(&provider, &key)),
        Effect::AddProvider {
            name,
            base_url,
            key,
        } => Outcome::ProviderAdded(reload(setup.add_provider(&name, &base_url, key.as_ref()))),
        Effect::AddLocalModel(path) => {
            let r = setup.add_local_file(&path);
            if r.is_ok() {
                let _ = host.reload_config();
            }
            Outcome::LocalAdded(r)
        }
        Effect::SetDefaultModel(model) => {
            Outcome::DefaultModelSet(reload(setup.set_default_model(&model)).map(|()| model))
        }
        Effect::SetServerBinary(path) => {
            Outcome::ServerBinarySet(reload(setup.set_server_binary(&path)))
        }
        Effect::SetDefaultMode(mode) => {
            Outcome::DefaultModeSet(reload(setup.set_default_mode(mode)))
        }
        Effect::SetModelWindow {
            provider,
            model,
            tokens,
        } => Outcome::ProviderAdded(reload(setup.set_model_window(&provider, &model, tokens))),
        Effect::ChangeLocalModel { model, change } => {
            use low_view::app::LocalModelChange;
            let (key, value) = match change {
                LocalModelChange::Context(ctx) => ("ctx", toml::Value::Integer(ctx.into())),
                LocalModelChange::KvCache(kv) => ("kv", toml::Value::String(kv)),
            };
            let written = settings::set_local_model(host.paths(), &model, key, Some(value))
                .map_err(|e| e.to_string());
            Outcome::LocalModelChanged {
                result: reload(written),
                model,
            }
        }
        Effect::Settings(e) => Outcome::Settings(settings_write(setup, host, e)?),
        Effect::ReloadConfig => {
            let _ = host.reload_config();
            return None;
        }
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------

/// A rule as the engine reads it; answered at once.
pub fn check_rule(list: String, rule: String) -> SettingsOutcome {
    let result = settings::rule_check(&rule);
    SettingsOutcome::RuleChecked { list, rule, result }
}

/// Where each provider's key comes from, never the key.
fn key_rows(
    cfg: &low_core::config::Config,
    keys: &low_core::secrets::Keys,
    paths: &low_core::config::Paths,
) -> Vec<KeyRow> {
    settings::key_status(cfg, keys)
        .into_iter()
        .map(|k| KeyRow {
            checked: low_core::provider_state::last_check(paths, &k.provider).map(|c| {
                low_view::app::settings::KeyChecked {
                    at_ms: c.at_ms,
                    ok: c.ok,
                    latency_ms: c.latency_ms,
                }
            }),
            provider: k.provider,
            from: match k.origin {
                KeyOrigin::Env(var) => KeyFrom::Env(var),
                KeyOrigin::Keychain => KeyFrom::Keychain,
                KeyOrigin::File => KeyFrom::File,
                KeyOrigin::Missing => KeyFrom::Missing,
            },
        })
        .collect()
}

/// Who is signed in to the providers that sign in, and where their tokens are; never a
/// token.
fn account_rows(cfg: &low_core::config::Config, keys: &low_core::secrets::Keys) -> Vec<AccountRow> {
    use low_core::secrets::KeySource;
    settings::account_status(cfg, keys)
        .into_iter()
        .map(|(provider, account, source)| AccountRow {
            search_refused: settings::search_refused(keys.paths(), &provider),
            provider,
            account,
            stored: source.map(|s| match s {
                KeySource::Env(var) => KeyFrom::Env(var),
                KeySource::Keychain(_) => KeyFrom::Keychain,
                KeySource::File => KeyFrom::File,
            }),
        })
        .collect()
}

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// A program on the `PATH`.
fn on_path(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&exe))
        .find(|p| p.is_file())
}

/// Everything the Settings pages show: config.toml, the keys, the themes, and what is
/// known of this computer.
pub fn settings_load(host: &Host, setup: &Setup) -> Loaded {
    use low_core::config::Paths;
    let paths = host.paths();
    let (cfg, error) = settings::get(paths);
    let themes_dir = paths.themes_dir();
    let themes: Vec<low_view::Theme> = low_view::theme::names(&themes_dir)
        .iter()
        .filter_map(|n| low_view::theme::find(&themes_dir, n).ok())
        .collect();
    let prefs_file = paths.state.join("ui.toml");
    let prefs = low_view::UiPrefs::load(&prefs_file);
    let no_color = env_set("NO_COLOR");
    let chosen = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = if no_color {
        "mono".to_string()
    } else {
        low_view::theme::find(&themes_dir, &chosen)
            .map(|t| t.name)
            .unwrap_or_else(|_| "low-dark".into())
    };
    let show_thinking = if low_view::UiPrefs::sets_thinking(&prefs_file) {
        prefs.show_thinking
    } else {
        cfg.ui.show_thinking
    };
    let configured: Vec<&std::path::Path> =
        cfg.local.server_binary.as_deref().into_iter().collect();
    let facts = Facts {
        no_color,
        hf_token: env_set("HF_TOKEN"),
        low_command: on_path("low").map(|p| Paths::pretty(&p)),
        server_binary: low_local::binary::discover(&configured).map(|p| Paths::pretty(&p)),
        total_ram_mib: total_ram_mib(),
        config_file: paths.config_file().display().to_string(),
        themes_dir: themes_dir.display().to_string(),
        sessions_dir: paths.sessions_dir().display().to_string(),
        logs_dir: paths.logs_dir().display().to_string(),
        models_dir: paths.models_dir().display().to_string(),
        credentials_file: "credentials.toml".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        missing: host
            .projects()
            .into_iter()
            .filter(|p| !p.path.is_dir())
            .map(|p| p.id)
            .collect(),
        sandbox: Some(host.sandbox_status()),
        releases: host.has_releases(),
    };
    Loaded {
        config: serde_json::to_value(&cfg).unwrap_or_default(),
        error,
        keys: key_rows(&cfg, setup.keys(), host.paths()),
        accounts: account_rows(&cfg, setup.keys()),
        themes,
        theme,
        show_thinking,
        facts,
        layers: Default::default(),
    }
}

/// The computer's memory in MiB, for `low_memory = "auto"` (ui-spec.md 10.3).
#[cfg(feature = "native")]
pub fn total_ram_mib() -> Option<u64> {
    use sysinfo::{MemoryRefreshKind, RefreshKind, System};
    static TOTAL: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(|| {
        let ram = RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram());
        System::new_with_specifics(ram)
            .ok()
            .map(|sys| sys.total_memory() / (1024 * 1024))
            .filter(|&mib| mib > 0)
    })
}

/// Unknown without the window's dependencies, so `auto` leaves low-memory mode off.
#[cfg(not(feature = "native"))]
pub fn total_ram_mib() -> Option<u64> {
    None
}

/// Settings' writes, on the writes thread. The host re-reads config.toml after each.
fn settings_write(setup: &Setup, host: &Host, e: SettingsEffect) -> Option<SettingsOutcome> {
    use SettingsEffect as E;
    let paths = host.paths();
    let reload =
        |r: Result<(), String>| r.and_then(|()| host.reload_config().map_err(|e| e.to_string()));
    Some(match e {
        E::Set { key, value } => {
            let result = match settings::toml_value(&value, false) {
                Some(v) => settings::set(paths, &key, v).map_err(|e| e.to_string()),
                None => Err(format!("{key} cannot be taken out of config.toml here.")),
            };
            SettingsOutcome::Saved {
                key,
                value,
                result: reload(result),
            }
        }
        E::Prefs {
            theme,
            show_thinking,
        } => {
            let file = paths.state.join("ui.toml");
            let themes_dir = paths.themes_dir();
            let result = theme
                .map(|n| low_view::theme::find(&themes_dir, &n).map(|t| t.name))
                .transpose()
                .and_then(|theme| {
                    let shown = host.config().ui.show_thinking;
                    low_view::UiPrefs::change(&file, shown, theme, show_thinking)
                        .map_err(|e| format!("Cannot write {}: {e}", file.display()))
                });
            SettingsOutcome::Prefs(result)
        }
        E::SaveKey { provider, key } => {
            let result =
                settings::check_provider(&provider).and_then(|()| setup.store_key(&provider, &key));
            SettingsOutcome::KeySaved { provider, result }
        }
        E::RemoveKey(provider) => {
            let result = settings::check_provider(&provider).and_then(|()| {
                setup
                    .keys()
                    .remove(&provider)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            });
            SettingsOutcome::KeyRemoved { provider, result }
        }
        E::SaveServer {
            name,
            address,
            key,
            new,
        } => {
            let result = if new {
                setup.add_provider(&name, &address, key.as_ref())
            } else {
                settings::set(
                    paths,
                    &format!("providers.{name}.base_url"),
                    toml::Value::String(address),
                )
                .map_err(|e| e.to_string())
                .and_then(|()| match &key {
                    Some(k) => setup.store_key(&name, k),
                    None => Ok(()),
                })
            };
            let result =
                reload(result).map(|()| serde_json::to_value(host.config()).unwrap_or_default());
            SettingsOutcome::ServerSaved { name, result }
        }
        E::Unset(key) => {
            let result = settings::unset(paths, &key).map_err(|e| e.to_string());
            let result = reload(result);
            // What is in effect now: the default, or for a table such as `keys`, itself.
            let config = serde_json::to_value(host.config()).unwrap_or_default();
            let value = key
                .split('.')
                .try_fold(&config, |v, part| v.get(part))
                .cloned()
                .unwrap_or_default();
            SettingsOutcome::Saved { key, value, result }
        }
        E::SetKeys { action, chords } => {
            let result = match low_view::keymap::Action::from_name(&action) {
                None => Err(format!("No action is named {action}.")),
                Some(_) => {
                    settings::set_keys(paths, &action, chords.as_deref()).map_err(|e| e.to_string())
                }
            };
            let result = reload(result);
            let value = serde_json::to_value(&host.config().keys).unwrap_or_default();
            SettingsOutcome::Saved {
                key: "keys".into(),
                value,
                result,
            }
        }
        _ => return None,
    })
}
