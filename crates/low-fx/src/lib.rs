//! Runs the effects of the shared app model (`low_view::app::Effect`) against a session
//! host (`low_core::host::Host`), with no interface around it: the terminal's settings
//! area uses it, and the egui app can move onto it later (plan-tui-settings 5.4, D9).
//!
//! [`Executor::run`] runs one effect. What is known at once comes back as its outcome;
//! slower work runs on the runtime and its outcome goes to the sink given to
//! [`Executor::new`] as `AppAction::Done`. Writes to config.toml, ui.toml, the keys and a
//! project's own file go one at a time, in order, on a thread of their own, and the host
//! reads its configuration again after each. Changes to the list of projects go in the
//! same line, so a pin and then a removal are never done the other way round.
//!
//! The arms are `low-app/src/effects.rs` (and its `fx_*` files) with the window taken out:
//! the same host calls and the same outcomes. A dialog the terminal does not have answers
//! as a dialog that was cancelled. [`handler`] says who answers each effect: the host
//! through this executor, the settings screen itself, or only the apps.

mod models;
mod pages;
mod settings;
mod terminal;

use low_core::host::Host;
use low_core::secrets::Keys;
use low_types::{AppEvent, JobSpec};
use low_view::app::settings::{SettingsEffect, SettingsJob, SettingsOutcome};
use low_view::app::{AppAction, Effect, HostChange, JobPurpose, Outcome, TerminalEffect};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use tokio::sync::mpsc;

/// Where outcomes and the host's events go.
pub type Sink = Arc<dyn Fn(AppAction) + Send + Sync>;

/// What every effect needs.
#[derive(Clone)]
pub(crate) struct Env {
    pub host: Host,
    pub keys: Keys,
    /// The project folder Settings is open in, for its layers.
    pub project: Option<PathBuf>,
    /// Values the command line set for this run, by key: (`default_model`, `--model`).
    pub flags: Vec<(String, String)>,
}

/// Who answers an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handler {
    /// [`Executor::run`] runs it against the host.
    Host,
    /// The settings screen does it itself: a copy, an address, a path typed in place of a
    /// dialog, the app's own state.
    Screen,
    /// Only the apps raise it (their windows, a session view, onboarding); the executor
    /// does nothing with it.
    Apps,
}

/// Who answers `effect`.
pub fn handler(effect: &Effect) -> Handler {
    match effect {
        Effect::Copy(_)
        | Effect::OpenUrl(_)
        | Effect::Notify(_)
        | Effect::SaveState
        | Effect::Settings(SettingsEffect::PickFolder | SettingsEffect::PickProgram) => {
            Handler::Screen
        }
        // Restarting into a ready update: the screen decides whether to quit (not while
        // the session works or its message box holds text, unless "Restart now" asked),
        // and runs it here as it does, for the host's part (`Host::restart_after_update`).
        Effect::Settings(SettingsEffect::Restart) => Handler::Screen,
        // A view attached to a session, the review tab, the shell's requests, an engine in
        // a process of its own, and onboarding's look at this computer: the apps' own.
        Effect::Open(_)
        | Effect::Review(_)
        | Effect::Request(_)
        | Effect::RestartEngine
        | Effect::LoadLocal
        | Effect::FindKey(_) => Handler::Apps,
        _ => Handler::Host,
    }
}

/// A change to the list of projects, and its outcome.
type ProjectsChange = Box<dyn FnOnce(&Env) -> Option<Outcome> + Send>;

/// One write, done on the writes thread after the ones before it.
enum Write {
    /// To config.toml, ui.toml, the keys or a project's own file
    /// ([`settings::write`]): the host reads its configuration again after it.
    Settings(Effect),
    /// To the list of projects.
    Projects(ProjectsChange),
}

/// Runs effects against a [`Host`].
pub struct Executor {
    env: Env,
    rt: tokio::runtime::Handle,
    out: Sink,
    writes: std_mpsc::Sender<Write>,
}

impl Executor {
    /// An executor for `host`, running slow work on `rt` and sending what comes of it to
    /// `out`.
    pub fn new(
        host: Host,
        rt: tokio::runtime::Handle,
        out: impl Fn(AppAction) + Send + Sync + 'static,
    ) -> Self {
        let keys = Keys::new(host.paths());
        Self::with_env(
            Env {
                host,
                keys,
                project: None,
                flags: Vec::new(),
            },
            rt,
            Arc::new(out),
        )
    }

    fn with_env(env: Env, rt: tokio::runtime::Handle, out: Sink) -> Self {
        let (writes, rx) = std_mpsc::channel::<Write>();
        let (w_env, w_out) = (env.clone(), out.clone());
        std::thread::Builder::new()
            .name("low-fx-writes".into())
            .spawn(move || {
                for write in rx {
                    let done = match write {
                        Write::Settings(effect) => settings::write(&w_env, effect),
                        Write::Projects(f) => f(&w_env),
                    };
                    if let Some(o) = done {
                        w_out(AppAction::Done(o));
                    }
                }
            })
            .expect("a thread for the writes");
        Executor {
            env,
            rt,
            out,
            writes,
        }
    }

    /// The project folder Settings is open in (its files' layers, and a write for this
    /// project only for you), and the values command-line flags set for this run.
    pub fn with_project(self, project: Option<PathBuf>, flags: Vec<(String, String)>) -> Self {
        let Executor {
            mut env, rt, out, ..
        } = self;
        env.project = project;
        env.flags = flags;
        Self::with_env(env, rt, out)
    }

    /// Keys read and saved through `keys` instead of the process's default keychain
    /// (tests: a `MemoryKeyStore`, or none).
    pub fn with_keys(self, keys: Keys) -> Self {
        let Executor {
            mut env, rt, out, ..
        } = self;
        env.keys = keys;
        Self::with_env(env, rt, out)
    }

    pub fn host(&self) -> &Host {
        &self.env.host
    }

    /// Forward the host's events to the sink as `AppAction::Host`, from the runtime.
    pub fn forward(&self, mut events: mpsc::UnboundedReceiver<AppEvent>) {
        let out = self.out.clone();
        self.rt.spawn(async move {
            while let Some(e) = events.recv().await {
                out(AppAction::Host(e));
            }
        });
    }

    /// Run `f` off the caller's thread and send its outcome.
    fn blocking(&self, f: impl FnOnce(&Env) -> Option<Outcome> + Send + 'static) {
        let (env, out) = (self.env.clone(), self.out.clone());
        self.rt.spawn_blocking(move || {
            if let Some(o) = f(&env) {
                out(AppAction::Done(o));
            }
        });
    }

    /// Run `f` on the runtime and send what it gives.
    fn spawn<F>(&self, f: impl FnOnce(Host, Sink) -> F + Send + 'static)
    where
        F: std::future::Future<Output = Option<Outcome>> + Send + 'static,
    {
        let (host, out) = (self.env.host.clone(), self.out.clone());
        self.rt.spawn(async move {
            if let Some(o) = f(host, out.clone()).await {
                out(AppAction::Done(o));
            }
        });
    }

    /// Queue a write: written in order after the writes before it.
    fn write(&self, effect: Effect) {
        let _ = self.writes.send(Write::Settings(effect));
    }

    /// Queue a change to the list of projects, in order with the writes, and send its
    /// outcome.
    fn projects(&self, f: impl FnOnce(&Env) -> Option<Outcome> + Send + 'static) {
        let _ = self.writes.send(Write::Projects(Box::new(f)));
    }

    /// Run one effect. The outcome, when known at once, is for the caller to reduce
    /// before anything else; the rest arrives through the sink.
    pub fn run(&self, effect: Effect) -> Option<Outcome> {
        let host = &self.env.host;
        match effect {
            Effect::Settings(e) => return self.settings(e),
            Effect::Mcp(e) => self.spawn(move |h, _| async move { Some(pages::mcp(h, e).await) }),
            Effect::Usage(e) => {
                self.spawn(move |h, _| async move { Some(pages::usage(h, e).await) })
            }
            Effect::Permissions(e) => {
                self.blocking(move |env| Some(pages::permissions(&env.host, e)))
            }
            Effect::Terminal(TerminalEffect::Doctor) => self.spawn(|h, _| async move {
                let text = low_core::diagnostics::report(h.paths(), &h.config()).await;
                Some(Outcome::Terminal(low_view::app::TerminalOutcome::Doctor(
                    text,
                )))
            }),
            Effect::Terminal(t) => {
                self.blocking(move |env| Some(Outcome::Terminal(terminal::run(env, t))))
            }
            Effect::LoadSkills(project) => {
                return Some(Outcome::Skills {
                    skills: host.skills(project.as_ref()),
                    project,
                });
            }
            e @ (Effect::ReloadConfig
            | Effect::StoreKey { .. }
            | Effect::AddProvider { .. }
            | Effect::AddLocalModel(_)
            | Effect::SetDefaultModel(_)
            | Effect::SetServerBinary(_)
            | Effect::SetDefaultMode(_)
            | Effect::SetModelWindow { .. }
            | Effect::ChangeLocalModel { .. }) => self.write(e),

            // Projects and sessions.
            Effect::AddProject(path) => self.projects(move |env| {
                Some(Outcome::ProjectAdded(
                    env.host.add_project(&path).map_err(|e| e.to_string()),
                ))
            }),
            Effect::LoadProjects => {
                self.blocking(|env| Some(Outcome::Projects(env.host.projects())))
            }
            Effect::LoadSessions(project) => self.blocking(move |env| {
                let list = env.host.sessions(&project);
                Some(Outcome::Sessions { project, list })
            }),
            Effect::LoadArchived(project) => self.blocking(move |env| {
                let list = env.host.sessions_archived(&project);
                Some(Outcome::Archived { project, list })
            }),
            Effect::RelocateProject { project, path } => self.spawn(|h, _| async move {
                let result = h.relocate_project(&project, &path).await.map(|_| ());
                Some(changed(HostChange::Relocate, project, result))
            }),
            Effect::RenameSession { project, id, title } => self.blocking(move |env| {
                let result = env.host.rename_session(&project, &id, &title);
                Some(changed(HostChange::Rename, project, result))
            }),
            Effect::ArchiveSession {
                project,
                id,
                archived,
            } => self.blocking(move |env| {
                let what = if archived {
                    HostChange::Archive
                } else {
                    HostChange::Unarchive
                };
                let result = env.host.archive_session(&project, &id, archived);
                Some(changed(what, project, result))
            }),
            Effect::SetProjectFlags { project, flags } => self.projects(move |env| {
                let result = env.host.set_project_flags(&project, flags).map(|_| ());
                Some(changed(HostChange::Pin, project, result))
            }),
            Effect::RemoveProject(project) => self.projects(move |env| {
                env.host.remove_project(&project);
                Some(changed(HostChange::Remove, project, Ok(())))
            }),
            Effect::Close(id) => host.close(&id),
            Effect::Fork { project, id, at } => self.blocking(move |env| {
                Some(Outcome::Forked {
                    from: id.clone(),
                    result: env.host.fork(&project, &id, at).map_err(|e| e.to_string()),
                })
            }),
            Effect::Scratch => self.blocking(|env| {
                Some(Outcome::Scratch(
                    env.host.scratch_project().map_err(|e| e.to_string()),
                ))
            }),

            // The terminal has no dialogs: a path is typed instead, so these answer as a
            // dialog that was cancelled.
            Effect::PickFolder => return Some(Outcome::FolderPicked(None)),
            Effect::PickProjectFolder(project) => {
                return Some(Outcome::ProjectFolderPicked {
                    project,
                    path: None,
                });
            }
            Effect::PickModelFile => return Some(Outcome::ModelFilePicked(None)),
            Effect::PickServerBinary => return Some(Outcome::ServerBinaryPicked(None)),

            // Keys, accounts and jobs.
            Effect::FindAccount(provider) => self.blocking(move |env| {
                Some(Outcome::AccountFound {
                    provider,
                    account: low_core::settings::account_status(&env.host.config(), &env.keys)
                        .into_iter()
                        .find(|(id, ..)| id == provider.id())
                        .map(|(_, account, _)| account),
                })
            }),
            Effect::CheckKey { provider, key } => self.blocking(move |env| {
                // Reading a saved key may wait on the keychain; the key goes to the job only.
                let purpose = JobPurpose::KeyCheck(provider);
                let key = key.map(|k| k.trimmed().to_string()).or_else(|| {
                    env.keys
                        .lookup(provider.id(), settings::cloud_kind(provider), None)
                        .map(|(k, _)| k.expose().to_string())
                });
                Some(match key {
                    Some(key) => Outcome::JobStarted {
                        id: env.host.start_job(JobSpec::ValidateKey {
                            provider: provider.id().to_string(),
                            key,
                        }),
                        purpose,
                    },
                    None => Outcome::JobFailed {
                        purpose,
                        error: "No key is saved for this provider; paste one.".into(),
                    },
                })
            }),
            Effect::StartJob { spec, purpose } => {
                let id = host.start_job(spec);
                return Some(Outcome::JobStarted { id, purpose });
            }
            Effect::CancelJob(id) => host.cancel_job(id),
            Effect::DiscardJob(id) => {
                host.discard_job(id);
            }

            // The model manager.
            Effect::LoadModels => self.spawn(|h, _| models::overview(h)),
            Effect::LoadModelRows => {
                self.blocking(|env| Some(Outcome::ModelRows(env.host.model_rows())))
            }
            Effect::LoadDownloads => {
                self.blocking(|env| Some(Outcome::Unfinished(env.host.unfinished_jobs())))
            }
            Effect::RunModel(model) => self.spawn(|h, _| models::run(h, model)),
            Effect::StopModel(model) => self.spawn(|h, _| models::stop(h, model)),
            Effect::DeleteModel(model) => self.spawn(|h, out| models::delete(h, out, model)),
            Effect::ListFiles { key, spec } => self.spawn(|h, _| models::files(h, key, spec)),
            Effect::PlanModel { model, ctx, kv } => {
                self.spawn(move |h, _| models::plan(h, model, ctx, kv))
            }

            // The file manager.
            Effect::Reveal(path) => {
                let _ = low_core::open::reveal(&path);
            }
            Effect::OpenLogs => {
                let _ = low_core::open::reveal(&host.paths().logs_dir());
            }

            // The screen's own, and the apps' own: nothing to do here.
            Effect::Copy(_)
            | Effect::OpenUrl(_)
            | Effect::Notify(_)
            | Effect::SaveState
            | Effect::Open(_)
            | Effect::Review(_)
            | Effect::Request(_)
            | Effect::RestartEngine
            | Effect::LoadLocal
            | Effect::FindKey(_) => {}
        }
        None
    }

    /// Settings' effects (ui-spec.md 6.4). Writes go one at a time, in order; what is known
    /// at once (a rule's check, a job's id) is returned.
    fn settings(&self, e: SettingsEffect) -> Option<Outcome> {
        use SettingsEffect as E;
        let host = &self.env.host;
        let now = |o: SettingsOutcome| Some(Outcome::Settings(o));
        let job = |spec: JobSpec, job: SettingsJob| {
            now(SettingsOutcome::JobStarted {
                id: host.start_job(spec),
                job,
            })
        };
        match e {
            E::Load => self.blocking(|env| {
                Some(Outcome::Settings(SettingsOutcome::Loaded(Box::new(
                    settings::load(env),
                ))))
            }),
            E::LoadKeys => self.blocking(|env| {
                let h = &env.host;
                Some(Outcome::Settings(SettingsOutcome::Keys(
                    settings::key_rows(&h.config(), &env.keys, h.paths()),
                )))
            }),
            E::LoadAccounts => self.blocking(|env| {
                Some(Outcome::Settings(SettingsOutcome::Accounts(
                    settings::account_rows(&env.host.config(), &env.keys),
                )))
            }),
            // It may run llama-server and ask servers for their models: off this thread.
            E::Diagnostics => self.spawn(|h, _| async move {
                let text = low_core::diagnostics::report(h.paths(), &h.config()).await;
                Some(Outcome::Settings(SettingsOutcome::Diagnostics(text)))
            }),
            E::CheckSandbox => self.spawn(|h, _| async move {
                Some(Outcome::Settings(SettingsOutcome::Sandbox(
                    h.sandbox_check().await,
                )))
            }),
            E::CheckUpdates => self.spawn(|h, _| async move {
                Some(Outcome::Settings(SettingsOutcome::Updates(
                    h.check_updates().await.map_err(|e| e.to_string()),
                )))
            }),
            e @ (E::Set { .. }
            | E::Unset(_)
            | E::SetIn { .. }
            | E::UnsetIn { .. }
            | E::SetKeys { .. }
            | E::Prefs { .. }
            | E::SaveKey { .. }
            | E::RemoveKey(_)
            | E::SaveServer { .. }) => self.write(Effect::Settings(e)),
            E::TestKey(provider) => {
                self.blocking(move |env| Some(settings::test_key(env, provider)))
            }
            E::ListModels(provider) => {
                return job(
                    JobSpec::ListModels {
                        provider: provider.clone(),
                    },
                    SettingsJob::ServerList(provider),
                );
            }
            E::SignIn {
                provider,
                consent,
                fresh,
            } => {
                return job(
                    JobSpec::SignIn {
                        provider: provider.clone(),
                        consent,
                        fresh,
                    },
                    SettingsJob::SignIn(provider),
                );
            }
            E::SignOut(provider) => {
                return job(
                    JobSpec::SignOut {
                        provider: provider.clone(),
                    },
                    SettingsJob::SignOut(provider),
                );
            }
            E::PlanModels(provider) => {
                return job(
                    JobSpec::ListModels {
                        provider: provider.clone(),
                    },
                    SettingsJob::PlanModels(provider),
                );
            }
            E::StartUpdate => return job(JobSpec::Update, SettingsJob::Update),
            // The screen catches it and decides whether to quit; once it does, this tells
            // the host that the ready update goes in place on the way out and LOW opens
            // again. When it cannot, the update shows why.
            E::Restart => {
                if let Err(e) = host.restart_after_update() {
                    return now(SettingsOutcome::JobFailed {
                        job: SettingsJob::Update,
                        error: e.to_string(),
                    });
                }
            }
            E::CheckRule { list, rule } => {
                let result = low_core::settings::rule_check(&rule);
                return now(SettingsOutcome::RuleChecked { list, rule, result });
            }
            // A path is typed instead of chosen: as a dialog that was cancelled.
            E::PickFolder => return now(SettingsOutcome::FolderPicked(None)),
            E::PickProgram => return now(SettingsOutcome::ProgramPicked(None)),
            E::AddProject => {}
            E::UpdateProject { id, flags } => self.projects(move |env| {
                env.host.set_project_flags(&id, flags).err().map(|e| {
                    Outcome::Settings(SettingsOutcome::ProjectFailed(format!(
                        "Could not change the project: {e}"
                    )))
                })
            }),
            E::RemoveProject(id) => self.projects(move |env| {
                env.host.remove_project(&id);
                None
            }),
            E::Reveal(path) => {
                let _ = low_core::open::reveal(&path);
            }
        }
        None
    }
}

/// The outcome of a change through the host.
fn changed(
    what: HostChange,
    project: low_types::ProjectId,
    result: Result<(), low_core::host::HostError>,
) -> Outcome {
    Outcome::Changed {
        what,
        project,
        result: result.map_err(|e| e.to_string()),
    }
}
