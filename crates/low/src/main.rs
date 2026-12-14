//! `low`: a lean AI agent harness for low-end machines.

mod agent_print;
mod app_cmd;
mod attach_cmd;
mod auth_cmd;
mod cli;
mod doctor;
mod host_cmd;
mod interactive;
mod local_cmd;
mod mcp_cmd;
mod print;
mod sessions_cmd;
mod settings_cmd;
mod settings_host;
mod settings_selftest;
mod setup;
mod trust_prompt;
mod update_cmd;
mod usage_cmd;

use clap::Parser;
use cli::{Cli, Cmd};
use low_core::config::{self, Paths};
use std::process::ExitCode;

fn main() -> ExitCode {
    // Started as the sandbox's probe: run it, and nothing else.
    if let Some(code) = low_core::sandbox::probe_child() {
        return code;
    }
    // Started as the sandbox's network relay (the allowlist inside bubblewrap): the same.
    if let Some(code) = low_core::sandbox::shim_child() {
        return code;
    }
    // Started as a reader of an attached file: do the one job, and nothing else.
    if let Some(code) = low_attach::worker::child() {
        return code;
    }
    let cli = Cli::parse();
    let paths = Paths::resolve();
    if matches!(cli.command, Some(Cmd::Host { .. })) {
        // stdout belongs to the protocol; the app reads the log from stderr.
        host_cmd::init_logging();
        // The Mac app starts the host with a desktop PATH; MCP servers and hooks need
        // `npx` and the like. Before the runtime's threads start.
        low_core::login_path::adopt();
    } else {
        init_logging(&paths);
    }
    // Saved API keys live in the OS keychain, unless `[secrets] store = "file"` or
    // LOW_KEYCHAIN=off keeps them in credentials.toml.
    low_core::secrets::use_os_keychain(&paths);
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(8)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("low: cannot start the async runtime: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(Cmd::Host { stdio, mock }) = &cli.command {
        let result = host_cmd::run(&rt, paths, *stdio, mock.as_deref(), cli.dangerously_auto);
        // A read of stdin may still be waiting after `shutdown`: do not wait for it.
        rt.shutdown_background();
        return match result {
            Ok(code) => code,
            Err(e) => {
                eprintln!("low: {e:#}");
                ExitCode::from(1)
            }
        };
    }
    if let Some(Cmd::App { path, dry_run }) = &cli.command {
        return match app_cmd::run(&rt, &cli, &paths, path.as_deref(), *dry_run) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("low: {e:#}");
                ExitCode::from(1)
            }
        };
    }
    if let Some(Cmd::Settings(args)) = &cli.command {
        return match settings_cmd::run(&rt, args.clone(), paths) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("low: {e:#}");
                ExitCode::from(1)
            }
        };
    }
    if let Some(Cmd::Update { check }) = &cli.command {
        // Before config.toml is read: a broken config never stops an update.
        return match rt.block_on(update_cmd::run(*check)) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("low: {e:#}");
                ExitCode::from(1)
            }
        };
    }
    if cli.print.is_none() && !cli.attach.is_empty() {
        eprintln!("low: --attach goes with -p; in the terminal interface, use /attach");
        return ExitCode::from(2);
    }
    let interactive_cmd = cli.print.is_none() && matches!(cli.command, None | Some(Cmd::Tui));
    if interactive_cmd {
        return match interactive::run(&rt, cli, paths) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("low: {e:#}");
                ExitCode::from(1)
            }
        };
    }
    match rt.block_on(run(cli, paths)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("low: {e:#}");
            ExitCode::from(1)
        }
    }
}

async fn run(mut cli: Cli, paths: Paths) -> anyhow::Result<ExitCode> {
    let cfg = config::load_user(&paths)?;
    let resume = sessions_cmd::resume_target(&cli, &paths)?;
    if let Some(r) = &resume
        && cli.model.is_none()
        && cli.base_url.is_none()
        && r.model.contains('/')
    {
        // Keep talking to the model the session used.
        cli.model = Some(r.model.clone());
    }
    if let Some(prompt) = cli.print.clone() {
        // A very broad folder (the home folder): never asked, so scripts go on; said once.
        let cwd = std::env::current_dir()?;
        if let Some(note) = trust_prompt::print_note(&paths, &cwd, std::env::home_dir().as_deref())
        {
            eprintln!("{note}");
        }
        let prompt = agent_print::with_stdin(prompt)?;
        // `LOW_MOCK_SCRIPT=<file>` (hidden): the scripted model, as in the terminal.
        let target = match interactive::paced::from_env()
            .or_else(|| interactive::paced::replies_from_env(&paths))
        {
            Some(t) => t,
            None => {
                low_core::wiring::resolve(&cli.model_request(), &cfg, &paths, &local_cmd::progress)
                    .await?
            }
        };
        let owned = target.owned_server.clone();
        let result = if cli.no_tools {
            print::run_plain(&cli, &cfg, &paths, target, prompt).await
        } else {
            agent_print::run(&cli, &cfg, &paths, target, prompt, resume).await
        };
        if let Some(id) = owned {
            // keep_alive = "session": free the model's memory when we are done.
            let _ = low_core::local::manager(&paths).stop(&id).await;
        }
        return result;
    }
    match cli.command {
        Some(Cmd::Setup) => setup::run(&paths).await,
        Some(Cmd::Doctor) => doctor::run(&paths, &cfg).await,
        Some(Cmd::Tui)
        | Some(Cmd::App { .. })
        | Some(Cmd::Host { .. })
        | Some(Cmd::Settings(_))
        | Some(Cmd::Update { .. })
        | None => {
            unreachable!("handled in main")
        }
        Some(Cmd::Auth { cmd }) => auth_cmd::run(cmd, &paths, &cfg).await,
        Some(Cmd::Sessions { cmd: None }) => sessions_cmd::list(&paths),
        Some(Cmd::Sessions {
            cmd: Some(cli::SessionsCmd::Fork { id, at }),
        }) => sessions_cmd::fork(&paths, &id, at),
        Some(Cmd::Sessions {
            cmd: Some(cli::SessionsCmd::Export { id, format, files }),
        })
        | Some(Cmd::Export { id, format, files }) => {
            sessions_cmd::export(&paths, &cfg, &id, format, files.as_deref())
        }
        Some(Cmd::Local { cmd }) => local_cmd::run(cmd, &paths, &cfg).await,
        Some(Cmd::Mcp { cmd }) => mcp_cmd::run(cmd, &paths, &cfg).await,
        Some(Cmd::Usage(args)) => usage_cmd::run(args, cli.model.as_deref(), &paths, &cfg).await,
    }
}

/// Logs go to a file only (never the terminal the UI draws on). Level via `LOW_LOG`.
fn init_logging(paths: &Paths) {
    let Ok(filter) = std::env::var("LOW_LOG") else {
        return;
    };
    let dir = paths.logs_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("low.log"))
    else {
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .try_init();
}
