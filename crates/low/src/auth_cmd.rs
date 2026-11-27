//! `low auth set|status|rm`.

use crate::cli::AuthCmd;
use anyhow::bail;
use low_core::config::{Config, Paths, ProviderType};
use low_core::secrets::{self, KeySource, Saved};
use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

/// Read a line from the terminal without echoing it.
pub fn read_hidden(prompt: &str) -> anyhow::Result<String> {
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    #[cfg(unix)]
    let restore = unsafe {
        let fd = 0;
        let mut term: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut term) == 0 {
            let old = term;
            term.c_lflag &= !libc::ECHO;
            libc::tcsetattr(fd, libc::TCSANOW, &term);
            Some(old)
        } else {
            None
        }
    };
    let mut line = String::new();
    let res = std::io::stdin().lock().read_line(&mut line);
    #[cfg(unix)]
    if let Some(old) = restore {
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &old);
        }
    }
    eprintln!();
    res?;
    Ok(line.trim().to_string())
}

pub fn run(cmd: AuthCmd, paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    match cmd {
        AuthCmd::Set { provider } => {
            let key = if std::io::stdin().is_terminal() {
                read_hidden(&format!("API key for {provider} (input hidden): "))?
            } else {
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line)?;
                line.trim().to_string()
            };
            if key.is_empty() {
                bail!("no key entered");
            }
            let saved = secrets::store(paths, &provider, &key)?;
            println!("saved the {provider} key to {}", saved.describe());
            if let Saved::File {
                keychain_error: Some(e),
                ..
            } = &saved
            {
                println!("note: the system keychain could not be used ({e})");
            }
            Ok(ExitCode::SUCCESS)
        }
        AuthCmd::Rm { provider } => {
            if secrets::remove(paths, &provider)? {
                println!("removed the saved {provider} key");
            } else {
                println!("no saved key for {provider}");
            }
            Ok(ExitCode::SUCCESS)
        }
        AuthCmd::Status => {
            let mut rows: Vec<(String, ProviderType, Option<String>)> =
                ["anthropic", "openai", "openrouter"]
                    .iter()
                    .filter_map(|id| secrets::builtin_kind(id).map(|k| (id.to_string(), k, None)))
                    .collect();
            for (id, pc) in &cfg.providers {
                if matches!(pc.kind, ProviderType::LlamaServer | ProviderType::Ollama) {
                    continue;
                }
                rows.retain(|r| &r.0 != id);
                rows.push((id.clone(), pc.kind, pc.api_key_env.clone()));
            }
            for (id, kind, env) in rows {
                let state = match secrets::lookup(&id, kind, env.as_deref(), paths) {
                    Some((_, KeySource::Env(v))) => format!("key from ${v}"),
                    Some((_, KeySource::Keychain(name))) => format!("key from {name}"),
                    Some((_, KeySource::File)) => "key from credentials.toml".to_string(),
                    None => format!(
                        "no key (set {} or run `low auth set {id}`)",
                        env.or_else(|| secrets::default_env_var(kind, &id))
                            .unwrap_or_else(|| "an env var".into())
                    ),
                };
                println!("  {id:<14} {state}");
            }
            let file = Paths::pretty(&paths.config.join("credentials.toml"));
            match secrets::default_store().filter(|s| s.available()) {
                Some(store) => println!(
                    "\nSaved keys go to {} (LOW_KEYCHAIN=off keeps them in {file} instead).",
                    store.name()
                ),
                None => println!("\nSaved keys go to {file} (readable only by you)."),
            }
            println!(
                "Claude needs an API key: Anthropic does not allow third-party apps to use claude.ai sign-in."
            );
            Ok(ExitCode::SUCCESS)
        }
    }
}
