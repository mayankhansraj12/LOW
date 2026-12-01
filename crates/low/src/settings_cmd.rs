//! `low settings` (plan-tui-settings 5.6): the settings area on its own, with no session,
//! and `list`, `get`, `set` and `unset`, which do the same without a full screen.
//!
//! The screen runs on an embedded host (`low_core::host::Host`) through
//! `low_fx::Executor`. The four plain commands are lane CLI's; until then they say so.
//! A project's shared `.low/settings.toml` is never written (owner decision Q5): `--local`
//! writes this project's file for this computer, `.low/settings.local.toml`.

use crate::interactive::prefs_file;
use clap::{Args, Subcommand};
use low_core::config::{self, Paths};
use low_core::host::{Host, HostConfig};
use low_tui::{AppHost, Target, TuiOptions};
use low_view::UiPrefs;
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Clone, Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct SettingsArgs {
    #[command(subcommand)]
    pub cmd: Option<SettingsCmd>,
    /// The section to open (`providers`, `mcp`, `keys`, …), or words to search for.
    pub section: Option<String>,
}

#[derive(Clone, Debug, Subcommand)]
pub enum SettingsCmd {
    /// Every setting as one line: "Context › Warn at = 70 %  (default)  [context.warn_pct]".
    List {
        /// Only the settings changed from LOW's defaults.
        #[arg(long)]
        changed: bool,
        /// Only the settings of one section.
        #[arg(long, value_name = "SECTION")]
        section: Option<String>,
        /// As JSON.
        #[arg(long)]
        json: bool,
    },
    /// The value of one setting, by its key of config.toml.
    Get { key: String },
    /// Set one setting in config.toml, keeping its comments.
    Set {
        key: String,
        value: String,
        /// In this project's own file for this computer (`.low/settings.local.toml`).
        #[arg(long)]
        local: bool,
    },
    /// Take a setting out of config.toml, so its default applies again.
    Unset {
        key: String,
        /// In this project's own file for this computer.
        #[arg(long)]
        local: bool,
    },
}

/// The project folder `low` runs in, for its layers: the current folder when it has
/// LOW's settings folder. Lane CLI asks the project list instead.
fn project_folder() -> Option<std::path::PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    cwd.join(".low").is_dir().then_some(cwd)
}

pub fn run(
    rt: &tokio::runtime::Runtime,
    args: SettingsArgs,
    paths: Paths,
) -> anyhow::Result<ExitCode> {
    if args.cmd.is_some() {
        eprintln!("low settings: {}", low_view::words::NOT_BUILT);
        return Ok(ExitCode::from(2));
    }
    let cfg = config::load_user(&paths).unwrap_or_default();
    let prefs_path = prefs_file(&paths);
    let prefs = UiPrefs::load(&prefs_path);
    let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = low_view::theme::load(&paths.themes_dir(), &name)
        .unwrap_or_else(|_| low_view::theme::low_dark());
    let opts = TuiOptions {
        theme,
        themes_dir: paths.themes_dir(),
        prefs,
        prefs_file: prefs_path,
        auto_allowed: false,
        gui_available: false,
        intro: false,
    };
    let target = Target::from_words(args.section.as_deref().unwrap_or(""));
    rt.block_on(async move {
        let mut hc = HostConfig::new(paths);
        hc.program = None;
        let (host, events) = Host::start(hc);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let fx = low_fx::Executor::new(host.clone(), tokio::runtime::Handle::current(), move |a| {
            let _ = tx.send(a);
        })
        .with_project(project_folder(), Vec::new());
        fx.forward(events);
        let app_host: Arc<dyn AppHost> = Arc::new(fx);
        let result = low_tui::run_settings(app_host, rx, opts, target, None).await;
        host.shutdown().await;
        result
    })?;
    Ok(ExitCode::SUCCESS)
}
