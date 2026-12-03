//! `low mcp`: the MCP servers config.toml and this folder name, their tools, and their
//! keys (docs/mcp.md).

use clap::Subcommand;
use low_core::config::{Config, Paths};
use low_core::mcp::Manager;
use low_core::secrets::Keys;
use std::io::{BufRead, IsTerminal};
use std::process::ExitCode;

#[derive(Clone, Debug, Subcommand)]
pub enum McpCmd {
    /// List the servers and their state. Starts nothing.
    List,
    /// Start a server and list its tools again, printing each.
    Refresh {
        /// The server's name in `[mcp.servers.<name>]`.
        name: String,
    },
    /// Save a server's key, read from the terminal (or stdin), or remove it.
    Key {
        /// The server's name in `[mcp.servers.<name>]`.
        name: String,
        /// Remove the saved key instead.
        #[arg(long)]
        remove: bool,
    },
}

/// The folder `low` runs in, and whether it is trusted, for the servers it adds.
fn here(paths: &Paths) -> Option<(std::path::PathBuf, bool)> {
    let cwd = std::env::current_dir().ok()?;
    let trusted = low_core::trust::is_trusted(paths, &cwd);
    Some((cwd, trusted))
}

/// A server as `low mcp list` prints it: its name, where it is configured and how LOW
/// reaches it, its state, its command line or URL, and what the state means; with
/// `tools`, each tool and whether it is offered.
fn print_server(s: &low_types::McpServerInfo, tools: bool) {
    use low_view::app::mcp as m;
    let [scope, transport] = m::chips(s);
    println!(
        "{}  ({scope}, {transport})  {}",
        s.name,
        m::state_words(s.state)
    );
    println!("    {}", s.target);
    let detail = m::detail_line(s);
    if !detail.is_empty() && detail != m::state_words(s.state) {
        println!("    {detail}");
    }
    if tools {
        for t in &s.tools {
            println!("    - {}: {}", t.name, m::tool_status(t));
        }
    }
}

pub async fn run(cmd: McpCmd, paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    let manager = Manager::new(paths.clone(), Keys::new(paths));
    let here = here(paths);
    let project = here.as_ref().map(|(p, t)| (p.as_path(), *t));
    let result = match cmd {
        McpCmd::List => {
            let servers = manager.servers(cfg, project);
            if servers.is_empty() {
                println!(
                    "No MCP servers. Add one to config.toml as [mcp.servers.<name>]; see docs/mcp.md."
                );
            }
            for s in &servers {
                print_server(s, false);
            }
            Ok(ExitCode::SUCCESS)
        }
        McpCmd::Refresh { name } => match manager.refresh(cfg, project, &name).await {
            Ok(s) => {
                print_server(&s, true);
                Ok(ExitCode::SUCCESS)
            }
            Err(e) => Err(anyhow::anyhow!(e)),
        },
        McpCmd::Key { name, remove } => {
            let key = if remove {
                None
            } else if std::io::stdin().is_terminal() {
                Some(crate::auth_cmd::read_hidden(&format!(
                    "Key for {name} (input hidden): "
                ))?)
            } else {
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line)?;
                Some(line.trim().to_string())
            };
            if key.as_deref() == Some("") {
                anyhow::bail!("no key entered");
            }
            let saving = key.is_some();
            manager
                .set_key(cfg, project, &name, key.as_deref())
                .map(|()| {
                    if saving {
                        println!("Saved the key for {name}; it is sent only to this server.");
                    } else {
                        println!("Removed the key for {name}.");
                    }
                    ExitCode::SUCCESS
                })
                .map_err(anyhow::Error::from)
        }
    };
    manager.shutdown().await;
    result
}
