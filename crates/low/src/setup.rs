//! `low setup`: a first-run guide. It picks where models run, saves API keys to the
//! private credentials file, and writes `default_model` (and the interface) to config.toml.

use crate::auth_cmd::read_hidden;
use crate::local_cmd::{self, PullArgs};
use anyhow::bail;
use low_core::catalog::{self, CatalogModel};
use low_core::config::{self, Config, Frontend, Paths, ProviderType, edit};
use low_core::local;
use low_core::secrets::{self, KeySource};
use low_local::{gguf, human_mem};
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

pub fn ask(prompt: &str, default: Option<&str>) -> anyhow::Result<String> {
    match default {
        Some(d) if !d.is_empty() => print!("{prompt} [{d}]: "),
        _ => print!("{prompt}: "),
    }
    std::io::stdout().flush()?;
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line)? == 0 {
        bail!("setup cancelled");
    }
    let t = line.trim();
    Ok(if t.is_empty() {
        default.unwrap_or_default().to_string()
    } else {
        t.to_string()
    })
}

pub fn yes(prompt: &str, default: bool) -> anyhow::Result<bool> {
    let a = ask(prompt, Some(if default { "Y/n" } else { "y/N" }))?;
    Ok(match a.to_ascii_lowercase().as_str() {
        "y" | "yes" => true,
        "n" | "no" => false,
        _ => default,
    })
}

/// A numbered menu; returns the chosen index.
fn choose(title: &str, options: &[String], default: usize) -> anyhow::Result<usize> {
    println!("\n{title}");
    for (i, o) in options.iter().enumerate() {
        println!("  {:>2}  {o}", i + 1);
    }
    loop {
        let a = ask("choose", Some(&(default + 1).to_string()))?;
        match a.parse::<usize>() {
            Ok(n) if (1..=options.len()).contains(&n) => return Ok(n - 1),
            _ => println!("type a number from 1 to {}", options.len()),
        }
    }
}

/// Pick one id from a long list: a menu when short, a search when long. `None` = typed
/// nothing usable.
fn pick_id(what: &str, ids: &[String]) -> anyhow::Result<Option<String>> {
    let mut shown: Vec<String> = ids.to_vec();
    loop {
        if shown.is_empty() {
            let typed = ask(&format!("{what} id"), None)?;
            return Ok((!typed.is_empty()).then_some(typed));
        }
        if shown.len() > 15 {
            let q = ask(
                &format!(
                    "{} {what}s available; type part of a name to search",
                    shown.len()
                ),
                None,
            )?;
            if q.is_empty() {
                continue;
            }
            let q = q.to_ascii_lowercase();
            let hits: Vec<String> = ids
                .iter()
                .filter(|m| m.to_ascii_lowercase().contains(&q))
                .cloned()
                .collect();
            if hits.is_empty() {
                println!("nothing matches `{q}`");
                continue;
            }
            shown = hits;
            continue;
        }
        let mut options = shown.clone();
        options.push("search again / type an id".into());
        let i = choose(&format!("Which {what}?"), &options, 0)?;
        if i < shown.len() {
            return Ok(Some(shown[i].clone()));
        }
        let typed = ask(
            &format!("{what} id, or part of one to search (Enter to cancel)"),
            None,
        )?;
        if typed.is_empty() {
            return Ok(None);
        }
        if ids.iter().any(|m| m == &typed) || ids.is_empty() {
            return Ok(Some(typed));
        }
        let q = typed.to_ascii_lowercase();
        shown = ids
            .iter()
            .filter(|m| m.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();
        if shown.is_empty() {
            // Not in the list (it may still be valid, e.g. a new model).
            return Ok(Some(typed));
        }
    }
}

fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(p),
    }
}

fn install_command() -> &'static str {
    if cfg!(target_os = "macos") {
        "brew install llama.cpp"
    } else if cfg!(windows) {
        "winget install llama.cpp"
    } else {
        "brew install llama.cpp, or a release from github.com/ggml-org/llama.cpp/releases"
    }
}

fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Install it with Homebrew:  brew install llama.cpp"
    } else if cfg!(windows) {
        "Install it with:  winget install llama.cpp   (or get a release from github.com/ggml-org/llama.cpp/releases)"
    } else {
        "Install it with Homebrew (brew install llama.cpp), your package manager, or a release \
         from github.com/ggml-org/llama.cpp/releases"
    }
}

async fn get_json(url: &str, headers: &[(&str, String)]) -> Result<serde_json::Value, u16> {
    let client = low_providers::http::client(Duration::from_secs(10));
    let mut rb = client.get(url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        rb = rb.header(*k, v);
    }
    let resp = rb.send().await.map_err(|_| 0u16)?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(status);
    }
    resp.json().await.map_err(|_| 0)
}

/// `data[].id` of an OpenAI-style model list.
fn model_ids(v: &serde_json::Value) -> Vec<String> {
    v.get("data")
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("id")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Make sure a key exists for `provider`, asking for one if needed. Returns it.
fn ensure_key(
    paths: &Paths,
    provider: &str,
    kind: ProviderType,
    where_to_get: &str,
) -> anyhow::Result<Option<String>> {
    if let Some((key, src)) = secrets::lookup(provider, kind, None, paths) {
        let from = match &src {
            KeySource::Env(v) => format!("the key in ${v}"),
            KeySource::Keychain(name) => format!("the key saved in {name}"),
            KeySource::File => "the key saved earlier".into(),
        };
        println!("\nFound {from} for {provider}.");
        if !yes("Enter a different key?", false)? {
            return Ok(Some(key.expose().to_string()));
        }
        if let KeySource::Env(v) = src {
            println!("note: ${v} is set, and it wins over a saved key until you unset it");
        }
    }
    println!("\nGet a key at {where_to_get}");
    let key = read_hidden(&format!("{provider} API key (input hidden): "))?;
    if key.is_empty() {
        println!("no key entered");
        return Ok(None);
    }
    let saved = secrets::store(paths, provider, &key)?;
    println!("saved to {}", saved.describe());
    if let secrets::Saved::File {
        keychain_error: Some(e),
        ..
    } = &saved
    {
        println!("note: the system keychain could not be used ({e})");
    }
    Ok(Some(key))
}

/// The suggested default: the largest catalog model that leaves ~40% of memory for
/// context and the rest of the machine (speed matters more than size on small machines).
fn default_pick(fitting: &[&CatalogModel], budget_mib: u64) -> Option<usize> {
    let room = budget_mib as f64 * 0.6 * 1024.0 * 1024.0 / 1e9;
    fitting
        .iter()
        .rposition(|m| m.smallest_gb <= room)
        .or((!fitting.is_empty()).then_some(0))
}

enum LocalPick {
    Existing(String),
    Catalog(String),
    Repo,
    File,
}

async fn setup_local(paths: &Paths, cfg: &Config, free_mib: u64) -> anyhow::Result<Option<String>> {
    let configured: Vec<&std::path::Path> =
        cfg.local.server_binary.as_deref().into_iter().collect();
    let mut have_server = true;
    match low_local::binary::discover(&configured) {
        Some(bin) => println!("\nllama-server: {}", Paths::pretty(&bin)),
        None => {
            have_server = false;
            println!("\nLocal models run on llama.cpp's llama-server, which is not installed yet.");
            println!("  {}", install_hint());
            println!("  (You can download a model now and install llama.cpp afterwards.)");
            let p = ask(
                "Path to a llama-server you already have (Enter to skip)",
                None,
            )?;
            if !p.is_empty() {
                let path = expand_home(&p);
                if path.is_file() {
                    edit::set_string(
                        paths,
                        Some("local"),
                        "server_binary",
                        &path.to_string_lossy(),
                    )?;
                    println!("saved local.server_binary");
                    have_server = true;
                } else {
                    println!("{} is not a file; skipping", path.display());
                }
            }
        }
    }
    let cfg = config::load_user(paths)?;

    let budget = free_mib.saturating_sub(cfg.local.gpu_headroom_mib);
    let fitting: Vec<&CatalogModel> = catalog::models()
        .iter()
        .filter(|m| m.likely_fits(budget))
        .collect();
    let mut options = Vec::new();
    let mut picks = Vec::new();
    for m in &cfg.local.models {
        options.push(format!("{} (already set up)", m.id));
        picks.push(LocalPick::Existing(m.id.clone()));
    }
    let width = fitting.iter().map(|m| m.id.len()).max().unwrap_or(0);
    for m in &fitting {
        options.push(format!(
            "{:<width$}  {} · {} · from {:.1} GB",
            m.id, m.name, m.about, m.smallest_gb
        ));
        picks.push(LocalPick::Catalog(m.id.clone()));
    }
    options.push("another model from Hugging Face (owner/name or a link)".into());
    picks.push(LocalPick::Repo);
    options.push("a .gguf file already on this computer".into());
    picks.push(LocalPick::File);
    let default = if cfg.local.models.is_empty() {
        default_pick(&fitting, budget).unwrap_or(0)
    } else {
        0
    };
    if fitting.len() < catalog::models().len() {
        println!(
            "\n({} larger suggested models are left out: they need more memory than this machine has)",
            catalog::models().len() - fitting.len()
        );
    }
    let i = choose("Which model?", &options, default)?;
    let id = match &picks[i] {
        LocalPick::Existing(id) => Some(id.clone()),
        LocalPick::Catalog(id) => {
            println!();
            local_cmd::pull_model(paths, &cfg, PullArgs::new(id.as_str())).await?
        }
        LocalPick::Repo => {
            let repo = ask("Hugging Face repo (e.g. owner/Model-GGUF)", None)?;
            if repo.is_empty() {
                return Ok(None);
            }
            println!();
            local_cmd::pull_model(paths, &cfg, PullArgs::new(repo)).await?
        }
        LocalPick::File => {
            let p = ask("Path to the .gguf file", None)?;
            let path = expand_home(&p);
            if let Err(e) = gguf::read_meta(&path) {
                bail!("{} is not a readable GGUF file: {e}", path.display());
            }
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            match edit::add_local_model(paths, &local::id_from_path(&path), &path, None)? {
                edit::Added::New(id) | edit::Added::Existing(id) => Some(id),
            }
        }
    };
    let Some(id) = id else {
        return Ok(None);
    };
    if have_server {
        // A quick look at how it will run (reads the file header only).
        let cfg = config::load_user(paths)?;
        if let Ok(m) = local::resolve_model(&cfg, &id)
            && let Ok(p) = local::prepare(&cfg, m, &local::FitOverrides::default()).await
        {
            println!("plan: {}", p.plan.describe());
            for n in &p.plan.notes {
                println!("note: {n}");
            }
        }
    } else {
        println!(
            "Before starting it, install llama.cpp: {}",
            install_command()
        );
    }
    Ok(Some(format!("local/{id}")))
}

async fn setup_anthropic(paths: &Paths) -> anyhow::Result<Option<String>> {
    let Some(key) = ensure_key(
        paths,
        "anthropic",
        ProviderType::Anthropic,
        "https://console.anthropic.com/settings/keys",
    )?
    else {
        return Ok(None);
    };
    // Listing models is free, and tells a mistyped key apart from a working one.
    match get_json(
        "https://api.anthropic.com/v1/models",
        &[
            ("x-api-key", key),
            (
                "anthropic-version",
                low_providers::anthropic::API_VERSION.into(),
            ),
        ],
    )
    .await
    {
        Ok(_) => println!("the key works"),
        Err(401 | 403) => {
            println!("warning: Anthropic rejected this key; check it with `low auth set anthropic`")
        }
        Err(_) => println!("could not check the key right now (offline?); continuing"),
    }
    let models = low_providers::anthropic::models();
    let options: Vec<String> = models
        .iter()
        .map(|m| match &m.pricing {
            Some(p) => format!(
                "{:<18} ${} in / ${} out per million tokens",
                m.id, p.input, p.output
            ),
            None => m.id.clone(),
        })
        .collect();
    let default = models
        .iter()
        .position(|m| m.id == low_providers::anthropic::DEFAULT_MODEL)
        .unwrap_or(0);
    let i = choose("Which Claude model?", &options, default)?;
    Ok(Some(format!("anthropic/{}", models[i].id)))
}

async fn setup_openai(paths: &Paths) -> anyhow::Result<Option<String>> {
    let Some(key) = ensure_key(
        paths,
        "openai",
        ProviderType::Openai,
        "https://platform.openai.com/api-keys",
    )?
    else {
        return Ok(None);
    };
    let mut ids = match get_json(
        "https://api.openai.com/v1/models",
        &[("authorization", format!("Bearer {key}"))],
    )
    .await
    {
        Ok(v) => {
            println!("the key works");
            model_ids(&v)
        }
        Err(401 | 403) => {
            println!("warning: OpenAI rejected this key; check it with `low auth set openai`");
            Vec::new()
        }
        Err(_) => Vec::new(),
    };
    // Chat models only.
    let skip = [
        "audio",
        "realtime",
        "tts",
        "transcribe",
        "whisper",
        "embedding",
        "moderation",
        "image",
        "dall-e",
        "search",
        "davinci",
        "babbage",
        "instruct",
    ];
    ids.retain(|id| {
        (id.starts_with("gpt-") || id.starts_with('o')) && !skip.iter().any(|s| id.contains(s))
    });
    ids.sort();
    ids.reverse();
    Ok(pick_id("model", &ids)?.map(|m| format!("openai/{m}")))
}

async fn setup_openrouter(paths: &Paths) -> anyhow::Result<Option<String>> {
    if ensure_key(
        paths,
        "openrouter",
        ProviderType::Openrouter,
        "https://openrouter.ai/settings/keys",
    )?
    .is_none()
    {
        return Ok(None);
    }
    let mut ids = get_json("https://openrouter.ai/api/v1/models", &[])
        .await
        .map(|v| model_ids(&v))
        .unwrap_or_default();
    ids.sort();
    Ok(pick_id("model", &ids)?.map(|m| format!("openrouter/{m}")))
}

async fn setup_ollama() -> anyhow::Result<Option<String>> {
    let Ok(v) = get_json("http://127.0.0.1:11434/api/tags", &[]).await else {
        println!("\nOllama is not answering on 127.0.0.1:11434.");
        println!(
            "Start it (`ollama serve`), get a model (`ollama pull <model>`), then run `low setup` again."
        );
        return Ok(None);
    };
    let ids: Vec<String> = v
        .get("models")
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("name")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        println!(
            "\nOllama has no models yet: get one with `ollama pull <model>`, then run setup again."
        );
        return Ok(None);
    }
    Ok(pick_id("model", &ids)?.map(|m| format!("ollama/{m}")))
}

async fn setup_custom(paths: &Paths) -> anyhow::Result<Option<String>> {
    let url = ask(
        "\nServer address (LM Studio uses http://127.0.0.1:1234/v1)",
        Some("http://127.0.0.1:1234/v1"),
    )?;
    let url = url.trim_end_matches('/').to_string();
    let id = ask("A short name for this server", Some("custom"))?.to_ascii_lowercase();
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || secrets::builtin_kind(&id).is_some()
        || id == "local"
    {
        bail!(
            "`{id}` cannot be used as a name (letters, digits, - and _; not a built-in provider)"
        );
    }
    let key = read_hidden("API key, if it needs one (input hidden; Enter for none): ")?;
    let auth: Vec<(&str, String)> = if key.is_empty() {
        Vec::new()
    } else {
        vec![("authorization", format!("Bearer {key}"))]
    };
    let mut base = url.clone();
    let mut ids = Vec::new();
    let tries = if url.ends_with("/v1") {
        vec![url.clone()]
    } else {
        vec![format!("{url}/v1"), url.clone()]
    };
    for b in tries {
        if let Ok(v) = get_json(&format!("{b}/models"), &auth).await {
            base = b;
            ids = model_ids(&v);
            break;
        }
    }
    if ids.is_empty() {
        println!("(could not list the server's models; type the model id)");
    }
    let Some(model) = pick_id("model", &ids)? else {
        return Ok(None);
    };
    let table = format!("providers.{id}");
    edit::set_string(paths, Some(&table), "type", "openai-compatible")?;
    edit::set_string(paths, Some(&table), "base_url", &base)?;
    if !key.is_empty() {
        secrets::store(paths, &id, &key)?;
    }
    Ok(Some(format!("{id}/{model}")))
}

pub async fn run(paths: &Paths) -> anyhow::Result<ExitCode> {
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        bail!(
            "`low setup` asks questions, so it needs a terminal. In scripts, save keys with \
             `low auth set` and edit {}",
            Paths::pretty(&paths.config_file())
        );
    }
    let cfg = config::load_user(paths)?;
    println!("LOW setup");
    println!(
        "Settings go to {}; API keys to a separate file only you can read.",
        Paths::pretty(&paths.config_file())
    );
    if let Some(m) = &cfg.default_model {
        println!("Current default model: {m}");
    }
    let hw = low_local::hw::probe();
    let (free_mib, machine) = local::machine_budget(&cfg).await;
    println!("This machine: {} RAM · {machine}", human_mem(hw.ram_total));

    let options = [
        "On this computer: private and free (GGUF models on llama.cpp)",
        "Anthropic Claude (API key)",
        "OpenAI (API key)",
        "OpenRouter (API key; many models)",
        "Ollama, running on this computer",
        "Another OpenAI-compatible server (LM Studio, vLLM, llama-server...)",
    ]
    .map(String::from);
    let model = match choose("Where should LOW run models?", &options, 0)? {
        0 => setup_local(paths, &cfg, free_mib).await?,
        1 => setup_anthropic(paths).await?,
        2 => setup_openai(paths).await?,
        3 => setup_openrouter(paths).await?,
        4 => setup_ollama().await?,
        _ => setup_custom(paths).await?,
    };
    let Some(model) = model else {
        println!("\nNo default model was set. Run `low setup` again any time.");
        return Ok(ExitCode::SUCCESS);
    };
    edit::set_string(paths, None, "default_model", &model)?;
    println!("\nDefault model: {model}");

    if cfg!(feature = "gui") {
        let options = [
            "terminal (switch to the window any time with /gui)",
            "window (switch back with /tui)",
        ]
        .map(String::from);
        let current = usize::from(cfg.ui.frontend == Frontend::Gui);
        let ui = choose("Which interface should `low` open?", &options, current)?;
        edit::set_string(
            paths,
            Some("ui"),
            "frontend",
            if ui == 1 { "gui" } else { "tui" },
        )?;
    }
    println!("\nSaved {}", Paths::pretty(&paths.config_file()));
    println!("  start:    low");
    println!("  one-off:  low -p \"what does this project do?\"");
    println!("  check:    low doctor");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_pick_leaves_room_for_context() {
        let all: Vec<&CatalogModel> = catalog::models().iter().collect();
        let fits = |budget: u64| -> Vec<&CatalogModel> {
            all.iter()
                .copied()
                .filter(|m| m.likely_fits(budget))
                .collect()
        };
        // 16 GB Apple Silicon: ~11 GB for models.
        let f = fits(11_099);
        assert_eq!(f[default_pick(&f, 11_099).unwrap()].id, "bonsai-2.5-27b");
        // 8 GB machine.
        let f = fits(4_700);
        assert_eq!(f[default_pick(&f, 4_700).unwrap()].id, "bonsai-2-9b");
        // 32 GB.
        let f = fits(21_000);
        assert_eq!(f[default_pick(&f, 21_000).unwrap()].id, "gpt-oss-20b");
        assert_eq!(default_pick(&[], 1000), None);
    }

    #[test]
    fn reads_model_lists() {
        let v: serde_json::Value =
            serde_json::from_str(r#"{"data":[{"id":"a"},{"id":"b"},{"x":1}]}"#).unwrap();
        assert_eq!(model_ids(&v), ["a", "b"]);
    }
}
