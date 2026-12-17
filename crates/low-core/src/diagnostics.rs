//! "Copy diagnostics" (ui-spec.md 6.4, Advanced): what `low doctor` prints, as text the
//! apps can copy. `low doctor` prints this report, after it has checked the sandbox.

use crate::config::{Config, Paths, ProviderType};
use low_local::{binary, human_bytes, human_mem, hw};
use low_providers::Provider;
use low_providers::openai_chat::{Dialect, OpenAiCompat};
use low_types::SignInState;
use std::fmt::Write;
use std::path::Path;

/// The llama-server flags LOW uses; the report says which this one lacks.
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

/// One `label value` line, the labels in a column.
fn line(out: &mut String, label: &str, value: impl AsRef<str>) {
    // Long labels (model ids) still get a gap before the value.
    let _ = writeln!(out, "  {label:<13} {}", value.as_ref());
}

fn exists(p: &Path) -> &'static str {
    if p.exists() {
        ""
    } else {
        "  (not created yet)"
    }
}

/// A sign-in slot as the report shows it.
fn account(slot: &str, info: &low_types::AccountInfo) -> String {
    let who = info
        .label
        .clone()
        .or_else(|| info.email.clone())
        .unwrap_or_else(|| "this account".into());
    match info.state {
        SignInState::SignedIn if info.plan_usage => format!("signed in as {who} · ChatGPT plan"),
        SignInState::SignedIn => format!(
            "signed in as {who}, but plan use isn't enabled (run low auth login {slot} --consent)"
        ),
        SignInState::Expired => format!("sign-in expired for {who} (run low auth login {slot})"),
        SignInState::SignedOut | SignInState::None => {
            format!("not signed in (run low auth login {slot})")
        }
    }
}

/// The report `low doctor` prints: the version, the system, the paths, llama.cpp and the
/// local models, the providers and the sign-ins. It may run llama-server and ask each
/// configured server for its models, so call it off the UI thread. Keys are never in it.
pub async fn report(paths: &Paths, cfg: &Config) -> String {
    let mut candidates: Vec<&Path> = Vec::new();
    if let Some(b) = &cfg.local.server_binary {
        candidates.push(b);
    }
    for m in &cfg.local.models {
        if let Some(b) = &m.binary {
            candidates.push(b);
        }
    }
    report_with(paths, cfg, binary::discover(&candidates)).await
}

/// [`report`], with llama-server at `server` (`None`: not found, and none is run). The
/// bridge's mock host passes `None`, so its tests run no llama-server.
pub async fn report_with(
    paths: &Paths,
    cfg: &Config,
    server: Option<std::path::PathBuf>,
) -> String {
    let mut out = format!("low {}\n", env!("CARGO_PKG_VERSION"));
    let o = &mut out;

    o.push_str("\nSystem\n");
    let hw = hw::probe();
    line(o, "OS", format!("{} ({})", hw.os_version, hw.arch));
    line(o, "CPU", format!("{} · {} threads", hw.cpu, hw.cpu_threads));
    line(
        o,
        "Memory",
        format!(
            "{} total · {} available · swap {} used",
            human_mem(hw.ram_total),
            human_mem(hw.ram_available),
            human_mem(hw.swap_used)
        ),
    );

    o.push_str("\nPaths\n");
    let cfg_file = paths.config_file();
    let shown = |p: &Path| format!("{}{}", Paths::pretty(p), exists(p));
    line(o, "config", shown(&cfg_file));
    line(o, "data", shown(&paths.data));
    line(o, "state", shown(&paths.state));
    line(o, "cache", shown(&paths.cache));

    o.push_str("\nLocal models (llama.cpp)\n");
    let mut gpus = hw.gpus.clone();
    match server {
        Some(path) => match binary::probe(&path).await {
            Ok(probe) => {
                line(
                    o,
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
                    line(o, "flags", "all flags LOW uses are supported");
                } else {
                    line(
                        o,
                        "flags",
                        format!("missing {} (LOW will skip them)", missing.join(", ")),
                    );
                }
            }
            Err(e) => line(
                o,
                "llama-server",
                format!("{} · probe failed: {e}", Paths::pretty(&path)),
            ),
        },
        None => line(
            o,
            "llama-server",
            "not found · set `local.server_binary` in config, $LLAMA_SERVER, or add it to PATH",
        ),
    }
    if gpus.is_empty() {
        line(o, "GPU", "none detected (CPU only)");
    }
    for g in &gpus {
        line(
            o,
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
        line(o, "models", "none registered yet");
    }
    for m in &cfg.local.models {
        let status = match std::fs::metadata(&m.path) {
            Ok(md) => human_bytes(md.len()),
            Err(_) => "file missing".into(),
        };
        line(o, &m.id, format!("{} · {status}", Paths::pretty(&m.path)));
    }

    o.push_str("\nProviders\n");
    let default = cfg
        .default_model
        .clone()
        .unwrap_or_else(|| "(not set)".into());
    line(o, "default", default);
    for (id, pc) in &cfg.providers {
        if pc.kind == ProviderType::Chatgpt {
            continue; // a sign-in: listed below
        }
        let key_state = match crate::secrets::api_key(id, pc) {
            Some(_) => "key set",
            None if crate::secrets::default_env_var(pc.kind, id).is_some()
                || pc.api_key_env.is_some() =>
            {
                "key missing"
            }
            None => "no key needed",
        };
        // Only an OpenAI-style server is asked for its models: another kind's key would go
        // to it in a header that kind does not use.
        let reach = match &pc.base_url {
            Some(_) if pc.kind == ProviderType::Anthropic => "custom endpoint".into(),
            Some(url) => {
                let p = OpenAiCompat::new(
                    id.clone(),
                    url,
                    crate::secrets::api_key(id, pc),
                    Dialect::Generic,
                );
                match p.list_models().await {
                    Ok(ms) => format!("reachable, {} model(s)", ms.len()),
                    Err(e) => format!("unreachable ({e})"),
                }
            }
            None => "default endpoint".into(),
        };
        line(o, id, format!("{:?} · {key_state} · {reach}", pc.kind));
    }
    // The built-in providers not configured above: a key from the environment or saved
    // with `low auth set`, as `low auth status` finds it.
    for name in crate::settings::KEYED {
        let Some(kind) = crate::secrets::builtin_kind(name) else {
            continue;
        };
        if cfg.providers.contains_key(name) {
            continue;
        }
        let state = match crate::secrets::lookup(name, kind, None, paths) {
            Some((_, crate::secrets::KeySource::Env(var))) => format!("key from ${var}"),
            Some((_, crate::secrets::KeySource::Keychain(store))) => format!("key from {store}"),
            Some((_, crate::secrets::KeySource::File)) => "key from credentials.toml".into(),
            None => match crate::secrets::default_env_var(kind, name) {
                Some(var) => format!("no key (set {var} or run `low auth set {name}`)"),
                None => format!("no key (run `low auth set {name}`)"),
            },
        };
        line(o, name, format!("built-in · {state}"));
    }
    // Sign in with ChatGPT: who is signed in, read from the saved record (no request).
    let keys = crate::secrets::Keys::new(paths);
    let mut accounts = crate::settings::account_status(cfg, &keys);
    if !accounts.iter().any(|(id, _, _)| id == "chatgpt") {
        accounts.insert(0, ("chatgpt".into(), Default::default(), None));
    }
    for (id, info, _) in &accounts {
        line(o, id, format!("ChatGPT sign-in · {}", account(id, info)));
    }
    // The shell commands run in, and how the attached-file readers are held, as `low
    // doctor` has always said them (`shell: …`, `readers: …`).
    o.push('\n');
    let spec = crate::shell::ShellSpec::resolve(&cfg.shell);
    o.push_str(&shell_line(&spec, spec.version().as_deref()));
    let _ = writeln!(o, "readers: {}", low_attach::jail::describe());
    // The sandbox as last checked (this runs no probe): whether commands run inside it,
    // then what the check found, as if it were on when it is off.
    let mut on = cfg.clone();
    on.sandbox.enabled = true;
    o.push_str(&crate::sandbox::describe(
        &crate::sandbox::status(cfg, paths),
        &crate::sandbox::status(&on, paths),
        &cfg.sandbox,
    ));
    o.push_str(
        "\nLOW never sends telemetry. Claude works with an API key; claude.ai subscription \
         login is not offered to third-party apps.\n",
    );
    out
}

/// `shell: Git Bash 2.47.1 · C:\Program Files\Git\bin\bash.exe`, and the shell
/// `[shell] windows` chose when it was not found.
pub fn shell_line(spec: &crate::shell::ShellSpec, version: Option<&str>) -> String {
    let info = spec.info();
    let mut out = format!("shell: {}", spec.name());
    if let Some(v) = version {
        out.push_str(&format!(" {v}"));
    }
    out.push_str(&format!(" · {}\n", info.path));
    if let Some(m) = spec.missing {
        let chosen = serde_json::to_value(m)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        out.push_str(&format!(
            "  [shell] windows = \"{chosen}\" was not found; set [shell] path to where it is\n"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_report_names_the_version_paths_models_and_sign_ins_and_no_keys() {
        let home = std::env::temp_dir().join(format!("low-diag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let cfg: Config = toml::from_str(
            "default_model = \"local/tiny\"\n[local]\nserver_binary = \"/nowhere/llama-server\"\n[[local.models]]\nid = \"tiny\"\npath = \"/nowhere/tiny.gguf\"\n",
        )
        .unwrap();
        // No llama-server is run.
        let r = report_with(&paths, &cfg, None).await;
        assert!(
            r.starts_with(&format!("low {}\n", env!("CARGO_PKG_VERSION"))),
            "{r}"
        );
        for part in ["\nSystem\n", "\nPaths\n", "\nProviders\n", "local/tiny"] {
            assert!(r.contains(part), "{part}: {r}");
        }
        assert!(r.contains("tiny") && r.contains("file missing"), "{r}");
        assert!(r.contains("chatgpt") && r.contains("not signed in"), "{r}");
        assert!(r.contains("(not created yet)"), "{r}");
        assert!(r.contains("llama-server  not found"), "{r}");
        assert!(
            r.contains("\nsandbox: off · commands run unsandboxed"),
            "the sandbox, off by default: {r}"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
