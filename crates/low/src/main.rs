//! `low`: a lean AI agent harness for low-end machines.

mod agent_print;
mod cli;
mod doctor;
mod local_cmd;
mod print;
mod wiring;

use clap::Parser;
use cli::{Cli, Cmd};
use low_core::config::{self, Paths};
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let paths = Paths::resolve();
    init_logging(&paths);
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
    match rt.block_on(run(cli, paths)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("low: {e:#}");
            ExitCode::from(1)
        }
    }
}

async fn run(cli: Cli, paths: Paths) -> anyhow::Result<ExitCode> {
    let cfg = config::load_user(&paths)?;
    if let Some(prompt) = cli.print.clone() {
        let prompt = agent_print::with_stdin(prompt)?;
        let target = wiring::resolve(&cli, &cfg).await?;
        let owned = target.owned_server.clone();
        let result = if cli.no_tools {
            print::run_plain(&cli, target, prompt).await
        } else {
            agent_print::run(&cli, &cfg, &paths, target, prompt).await
        };
        if let Some(id) = owned {
            // keep_alive = "session": free the model's memory when we are done.
            let _ = low_core::local::manager(&paths).stop(&id).await;
        }
        return result;
    }
    match cli.command {
        Some(Cmd::Doctor) => doctor::run(&paths, &cfg).await,
        Some(Cmd::Tui) | None => {
            eprintln!(
                "The terminal interface is being built. Try `low -p \"hello\"` or `low doctor`."
            );
            Ok(ExitCode::SUCCESS)
        }
        Some(Cmd::Gui) => {
            eprintln!("The graphical interface is being built.");
            Ok(ExitCode::from(2))
        }
        Some(Cmd::Local { cmd }) => local_cmd::run(cmd, &paths, &cfg).await,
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
