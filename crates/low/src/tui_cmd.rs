//! `low` / `low tui`: the interactive terminal interface.

use crate::agent_print::engine_config;
use crate::cli::Cli;
use low_core::config::{Config, Paths};
use low_core::engine;
use low_tui::{TuiExit, TuiOptions, UiPrefs};
use low_types::Op;
use std::io::IsTerminal;
use std::process::ExitCode;

pub fn prefs_file(paths: &Paths) -> std::path::PathBuf {
    paths.state.join("ui.toml")
}

pub async fn run(
    cli: &Cli,
    cfg: &Config,
    paths: &Paths,
    resume: Option<low_core::session::LoadedSession>,
) -> anyhow::Result<ExitCode> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        anyhow::bail!(
            "the terminal interface needs an interactive terminal; use `low -p \"...\"` in scripts"
        );
    }
    let target = crate::wiring::resolve(cli, cfg).await?;
    let owned = target.owned_server.clone();
    let ec = engine_config(cli, cfg, paths, &target, false, resume)?;
    let handle = engine::spawn(ec);

    let prefs_path = prefs_file(paths);
    let prefs = UiPrefs::load(&prefs_path);
    let theme_name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = low_view::theme::load(&paths.themes_dir(), &theme_name).unwrap_or_else(|e| {
        eprintln!("low: {e}; using low-dark");
        low_view::theme::low_dark()
    });
    let opts = TuiOptions {
        theme,
        themes_dir: paths.themes_dir(),
        prefs,
        prefs_file: prefs_path,
        auto_allowed: cli.dangerously_auto,
    };
    let exit = low_tui::run(handle.clone(), opts).await;
    handle.send(Op::Shutdown);
    if let Some(id) = owned {
        let _ = low_core::local::manager(paths).stop(&id).await;
    }
    match exit? {
        TuiExit::Quit => Ok(ExitCode::SUCCESS),
        TuiExit::SwitchToGui => {
            eprintln!("The graphical interface is not built yet; it arrives in a later stage.");
            Ok(ExitCode::SUCCESS)
        }
    }
}
