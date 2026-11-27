//! Interactive sessions: one engine, and a switch between the TUI and the GUI.
//!
//! The engine runs on the tokio runtime's worker threads; the frontends run on the main
//! thread (the GUI must). Switching frontends keeps the same engine, so nothing is lost or
//! re-read. A second switch to the GUI in one process re-executes `low gui --resume`,
//! because the window system allows only one event loop per process.

use crate::agent_print::engine_config;
use crate::cli::{Cli, Cmd};
#[cfg(feature = "gui")]
use anyhow::Context;
use low_core::config::{self, Frontend, Paths};
use low_core::engine;
use low_tui::{TuiExit, TuiOptions};
use low_types::Op;
use low_view::UiPrefs;
use std::io::IsTerminal;
use std::process::ExitCode;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Tui,
    Gui,
}

pub fn prefs_file(paths: &Paths) -> std::path::PathBuf {
    paths.state.join("ui.toml")
}

pub fn run(rt: &tokio::runtime::Runtime, mut cli: Cli, paths: Paths) -> anyhow::Result<ExitCode> {
    let mut cfg = config::load_user(&paths)?;
    let first_run = !paths.config_file().exists()
        && cli.model.is_none()
        && cli.base_url.is_none()
        && cli.resume.is_none()
        && !cli.continue_last;
    if first_run && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        println!("Welcome to LOW. No model is set up yet.");
        if crate::setup::yes("Set one up now?", true)? {
            let _ = rt.block_on(crate::setup::run(&paths))?;
            cfg = config::load_user(&paths)?;
            if cfg.default_model.is_none() {
                return Ok(ExitCode::SUCCESS);
            }
            println!();
        }
    }
    let resume = crate::sessions_cmd::resume_target(&cli, &paths)?;
    if let Some(r) = &resume
        && cli.model.is_none()
        && cli.base_url.is_none()
        && r.model.contains('/')
    {
        cli.model = Some(r.model.clone());
    }
    let mut which = match cli.command {
        Some(Cmd::Gui) => Which::Gui,
        Some(Cmd::Tui) => Which::Tui,
        _ if cfg.ui.frontend == Frontend::Gui => Which::Gui,
        _ => Which::Tui,
    };
    let terminal = std::io::stdout().is_terminal() && std::io::stdin().is_terminal();
    if which == Which::Tui && !terminal {
        anyhow::bail!(
            "the terminal interface needs an interactive terminal; use `low gui`, or `low -p \"...\"` in scripts"
        );
    }
    if which == Which::Gui && !cfg!(feature = "gui") {
        anyhow::bail!(
            "this build of low has no graphical interface (rebuild with `--features gui`)"
        );
    }

    let target = rt.block_on(low_core::wiring::resolve(
        &cli.model_request(),
        &cfg,
        &paths,
        &crate::local_cmd::progress,
    ))?;
    let owned = target.owned_server.clone();
    let ec = engine_config(&cli, &cfg, &paths, &target, false, resume)?;
    let handle = {
        let _rt = rt.enter();
        engine::spawn(ec)
    };

    let prefs_path = prefs_file(&paths);
    let load_theme = |prefs: &UiPrefs| {
        let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
        low_view::theme::load(&paths.themes_dir(), &name)
            .unwrap_or_else(|_| low_view::theme::low_dark())
    };
    #[cfg(feature = "gui")]
    let mut gui_used = false;

    let outcome: anyhow::Result<()> = loop {
        let prefs = UiPrefs::load(&prefs_path);
        match which {
            Which::Tui => {
                let opts = TuiOptions {
                    theme: load_theme(&prefs),
                    themes_dir: paths.themes_dir(),
                    prefs,
                    prefs_file: prefs_path.clone(),
                    auto_allowed: cli.dangerously_auto,
                    gui_available: cfg!(feature = "gui"),
                };
                match rt.block_on(low_tui::run(handle.clone(), opts)) {
                    Ok(TuiExit::Quit) => break Ok(()),
                    Ok(TuiExit::SwitchToGui) => which = Which::Gui,
                    Err(e) => break Err(e),
                }
            }
            Which::Gui => {
                #[cfg(feature = "gui")]
                {
                    let (snapshot, rx) =
                        rt.block_on(handle.attach()).context("the engine stopped")?;
                    if gui_used {
                        reexec_gui(&snapshot.session.id.0, owned.as_deref());
                    }
                    gui_used = true;
                    let opts = low_app::GuiOptions {
                        theme: load_theme(&prefs),
                        themes_dir: paths.themes_dir(),
                        prefs,
                        prefs_file: prefs_path.clone(),
                        auto_allowed: cli.dangerously_auto,
                        can_switch_to_tui: terminal,
                    };
                    match low_app::run_single(
                        handle.clone(),
                        rt.handle().clone(),
                        snapshot,
                        rx,
                        opts,
                    ) {
                        Ok(low_app::GuiExit::Closed) => break Ok(()),
                        Ok(low_app::GuiExit::SwitchToTui) => {
                            if !terminal {
                                eprintln!(
                                    "low: started without a terminal, so the session ends here; resume it with `low -c`"
                                );
                                break Ok(());
                            }
                            which = Which::Tui;
                        }
                        Err(e) => break Err(e),
                    }
                }
                #[cfg(not(feature = "gui"))]
                {
                    which = Which::Tui;
                }
            }
        }
    };

    handle.send(Op::Shutdown);
    if let Some(id) = owned {
        let _ = rt.block_on(low_core::local::manager(&paths).stop(&id));
    }
    outcome.map(|_| ExitCode::SUCCESS)
}

/// Hand the session to a fresh process for a second GUI window.
#[cfg(feature = "gui")]
fn reexec_gui(session_id: &str, owned: Option<&str>) -> ! {
    let exe = std::env::current_exe().unwrap_or_else(|_| "low".into());
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["gui", "--resume", session_id]);
    if let Some(id) = owned {
        // The new process adopts the running model and stops it when it is done.
        cmd.env("LOW_OWNED_SERVER", id);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = cmd.exec();
        eprintln!("low: cannot reopen the window: {err}");
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    {
        let code = cmd.status().ok().and_then(|s| s.code()).unwrap_or(1);
        std::process::exit(code);
    }
}
