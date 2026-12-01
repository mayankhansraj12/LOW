//! Runs the effects of the shared app model (`low_view::app::Effect`) against a session
//! host (`low_core::host::Host`), with no interface around it: the terminal's settings
//! area uses it, and the egui app can move onto it later (plan-tui-settings 5.4, D9).
//!
//! [`Executor::run`] runs one effect. What is known at once comes back as its outcome;
//! slower work runs on the runtime and its outcome goes to the sink given to
//! [`Executor::new`] as `AppAction::Done`. Writes to config.toml, ui.toml and a project's
//! own file go one at a time, in order, on a thread of their own, and the host reads its
//! configuration again after each.
//!
//! The seam built `Load`, `Set`, `Unset`, `SetIn`, `UnsetIn`, `Prefs`, `CheckRule`,
//! `ReloadConfig` and the terminal's own effects; every other effect answers "Not built
//! yet." where it has an outcome that can say so (lane FX brings the rest across from
//! `low-app/src/effects.rs`).

mod settings;
mod terminal;

use low_core::host::Host;
use low_core::secrets::Keys;
use low_types::AppEvent;
use low_view::app::settings::{SettingsEffect, SettingsJob, SettingsOutcome};
use low_view::app::{AppAction, Effect, Outcome};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use tokio::sync::mpsc;

/// Where outcomes and the host's events go.
pub type Sink = Arc<dyn Fn(AppAction) + Send + Sync>;

/// What an effect not brought across yet says.
pub const NOT_BUILT: &str = "Not built yet.";

/// What every write and read needs.
#[derive(Clone)]
pub(crate) struct Env {
    pub host: Host,
    pub keys: Keys,
    /// The project folder Settings is open in, for its layers.
    pub project: Option<PathBuf>,
    /// Values the command line set for this run, by key: (`default_model`, `--model`).
    pub flags: Vec<(String, String)>,
}

/// Runs effects against a [`Host`].
pub struct Executor {
    env: Env,
    rt: tokio::runtime::Handle,
    out: Sink,
    writes: std_mpsc::Sender<Effect>,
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
        let (writes, rx) = std_mpsc::channel::<Effect>();
        let (w_env, w_out) = (env.clone(), out.clone());
        std::thread::Builder::new()
            .name("low-fx-writes".into())
            .spawn(move || {
                for effect in rx {
                    if let Some(o) = settings::write(&w_env, effect) {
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

    /// Queue a write: written in order after the writes before it.
    fn write(&self, effect: Effect) {
        let _ = self.writes.send(effect);
    }

    /// Run one effect. The outcome, when known at once, is for the caller to reduce
    /// before anything else; the rest arrives through the sink.
    pub fn run(&self, effect: Effect) -> Option<Outcome> {
        use SettingsEffect as E;
        match effect {
            Effect::Settings(E::Load) => {
                self.blocking(|env| {
                    Some(Outcome::Settings(SettingsOutcome::Loaded(Box::new(
                        settings::load(env),
                    ))))
                });
                None
            }
            Effect::Settings(E::CheckRule { list, rule }) => {
                let result = low_core::settings::rule_check(&rule);
                Some(Outcome::Settings(SettingsOutcome::RuleChecked {
                    list,
                    rule,
                    result,
                }))
            }
            e @ Effect::Settings(
                E::Set { .. } | E::Unset(_) | E::SetIn { .. } | E::UnsetIn { .. } | E::Prefs { .. },
            ) => {
                self.write(e);
                None
            }
            Effect::ReloadConfig => {
                self.write(Effect::ReloadConfig);
                None
            }
            Effect::Terminal(low_view::app::TerminalEffect::Doctor) => {
                let (host, out) = (self.env.host.clone(), self.out.clone());
                self.rt.spawn(async move {
                    let text = low_core::diagnostics::report(host.paths(), &host.config()).await;
                    out(AppAction::Done(Outcome::Terminal(
                        low_view::app::TerminalOutcome::Doctor(text),
                    )));
                });
                None
            }
            Effect::LoadSkills(project) => Some(Outcome::Skills {
                skills: self.env.host.skills(project.as_ref()),
                project,
            }),
            Effect::Terminal(t) => {
                self.blocking(move |env| Some(Outcome::Terminal(terminal::run(env, t))));
                None
            }
            other => not_built(other),
        }
    }
}

/// The outcome that says an effect is not built yet, where its kind has one.
pub fn not_built(effect: Effect) -> Option<Outcome> {
    use SettingsEffect as E;
    use SettingsOutcome as O;
    fn no<T>() -> Result<T, String> {
        Err(NOT_BUILT.to_string())
    }
    let failed = |job| O::JobFailed {
        job,
        error: NOT_BUILT.into(),
    };
    let o = match effect {
        Effect::Settings(e) => match e {
            E::SetKeys { .. } => O::Saved {
                key: "keys".into(),
                value: serde_json::Value::Null,
                result: no(),
            },
            E::SaveKey { provider, .. } => O::KeySaved {
                provider,
                result: no(),
            },
            E::RemoveKey(provider) => O::KeyRemoved {
                provider,
                result: no(),
            },
            E::TestKey(p) => failed(SettingsJob::KeyTest(p)),
            E::ListModels(p) => failed(SettingsJob::ServerList(p)),
            E::SignIn { provider, .. } => failed(SettingsJob::SignIn(provider)),
            E::SignOut(p) => failed(SettingsJob::SignOut(p)),
            E::PlanModels(p) => failed(SettingsJob::PlanModels(p)),
            E::SaveServer { name, .. } => O::ServerSaved { name, result: no() },
            E::CheckUpdates => O::Updates(no()),
            E::PickFolder => O::FolderPicked(None),
            E::PickProgram => O::ProgramPicked(None),
            E::AddProject | E::UpdateProject { .. } | E::RemoveProject(_) => {
                O::ProjectFailed(NOT_BUILT.into())
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(Outcome::Settings(o))
}
