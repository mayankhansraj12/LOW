//! `low doctor`: what LOW can see on this machine.

use low_core::config::{Config, Paths};
use low_local::{binary, human_bytes, human_mem, hw};
use low_providers::Provider;
use low_providers::openai_chat::{Dialect, OpenAiCompat};
use std::path::Path;
use std::process::ExitCode;

const FLAGS_WANTED: &[&str] = &[
    "--ctx-size",
    "--cache-type-k",
    "--flash-attn",
    "--jinja",
    "--parallel",
    "--cache-ram",
    "--ctx-checkpoints",
    "--api-key",
    "--ubatch-size",
];

fn line(label: &str, value: impl AsRef<str>) {
    // Long labels (model ids) still get a gap before the value.
    println!("  {label:<13} {}", value.as_ref());
}

fn exists(p: &Path) -> &'static str {
    if p.exists() {
        ""
    } else {
        "  (not created yet)"
    }
}

pub async fn run(paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    println!("low {}", env!("CARGO_PKG_VERSION"));

    println!("\nSystem");
    let hw = hw::probe();
    line("OS", format!("{} ({})", hw.os_version, hw.arch));
    line("CPU", format!("{} · {} threads", hw.cpu, hw.cpu_threads));
    line(
        "Memory",
        format!(
            "{} total · {} available · swap {} used",
            human_mem(hw.ram_total),
            human_mem(hw.ram_available),
            human_mem(hw.swap_used)
        ),
    );

    println!("\nPaths");
    let cfg_file = paths.config_file();
    line(
        "config",
        format!("{}{}", Paths::pretty(&cfg_file), exists(&cfg_file)),
    );
    line(
        "data",
        format!("{}{}", Paths::pretty(&paths.data), exists(&paths.data)),
    );
    line(
        "state",
        format!("{}{}", Paths::pretty(&paths.state), exists(&paths.state)),
    );
    line(
        "cache",
        format!("{}{}", Paths::pretty(&paths.cache), exists(&paths.cache)),
    );

    println!("\nLocal models (llama.cpp)");
    let mut candidates: Vec<&Path> = Vec::new();
    if let Some(b) = &cfg.local.server_binary {
        candidates.push(b);
    }
    for m in &cfg.local.models {
        if let Some(b) = &m.binary {
            candidates.push(b);
        }
    }
    let mut gpus = hw.gpus.clone();
    match binary::discover(&candidates) {
        Some(path) => match binary::probe(&path).await {
            Ok(probe) => {
                line(
                    "llama-server",
                    format!("{} · {}", Paths::pretty(&path), probe.describe()),
                );
                if !probe.devices.is_empty() {
                    gpus = probe.devices.clone();
                }
                let missing: Vec<&str> = FLAGS_WANTED
                    .iter()
                    .copied()
                    .filter(|f| !probe.supports(f))
                    .collect();
                if missing.is_empty() {
                    line("flags", "all flags LOW uses are supported");
                } else {
                    line(
                        "flags",
                        format!("missing {} (LOW will skip them)", missing.join(", ")),
                    );
                }
            }
            Err(e) => line(
                "llama-server",
                format!("{} · probe failed: {e}", Paths::pretty(&path)),
            ),
        },
        None => line(
            "llama-server",
            "not found · set `local.server_binary` in config, $LLAMA_SERVER, or add it to PATH",
        ),
    }
    if gpus.is_empty() {
        line("GPU", "none detected (CPU only)");
    }
    for g in &gpus {
        line(
            &g.id,
            format!(
                "{} · {} MiB total, {} MiB free{}",
                g.name,
                g.total_mib,
                g.free_mib,
                if g.unified { " (shared with RAM)" } else { "" }
            ),
        );
    }
    if cfg.local.models.is_empty() {
        line("models", "none registered yet");
    }
    for m in &cfg.local.models {
        let status = match std::fs::metadata(&m.path) {
            Ok(md) => human_bytes(md.len()),
            Err(_) => "file missing".into(),
        };
        line(&m.id, format!("{} · {status}", Paths::pretty(&m.path)));
    }

    println!("\nProviders");
    let default = cfg
        .default_model
        .clone()
        .unwrap_or_else(|| "(not set)".into());
    line("default", default);
    for (id, pc) in &cfg.providers {
        if pc.kind == low_core::config::ProviderType::Chatgpt {
            continue; // a sign-in: listed below
        }
        let key_state = match low_core::secrets::api_key(id, pc) {
            Some(_) => "key set",
            None if low_core::secrets::default_env_var(pc.kind, id).is_some()
                || pc.api_key_env.is_some() =>
            {
                "key missing"
            }
            None => "no key needed",
        };
        let reach = match &pc.base_url {
            Some(url) => {
                let p = OpenAiCompat::new(
                    id.clone(),
                    url,
                    low_core::secrets::api_key(id, pc),
                    Dialect::Generic,
                );
                match p.list_models().await {
                    Ok(ms) => format!("reachable, {} model(s)", ms.len()),
                    Err(e) => format!("unreachable ({e})"),
                }
            }
            None => "default endpoint".into(),
        };
        line(id, format!("{:?} · {key_state} · {reach}", pc.kind));
    }
    for (var, name) in [
        ("ANTHROPIC_API_KEY", "anthropic"),
        ("OPENAI_API_KEY", "openai"),
    ] {
        if !cfg.providers.contains_key(name) {
            let state = if std::env::var_os(var).is_some() {
                "key set"
            } else {
                "no key"
            };
            line(name, format!("built-in · {state} ({var})"));
        }
    }
    // Sign in with ChatGPT: who is signed in, read from the saved record (no request).
    let keys = low_core::secrets::Keys::new(paths);
    for (id, line_text) in crate::auth_cmd::account_rows(cfg, &keys) {
        line(&id, format!("ChatGPT sign-in · {line_text}"));
    }
    println!(
        "\nLOW never sends telemetry. Claude works with an API key; claude.ai subscription \
         login is not offered to third-party apps."
    );
    Ok(ExitCode::SUCCESS)
}
