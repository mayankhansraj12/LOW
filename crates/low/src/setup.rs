//! `low setup`: a first-run guide. It picks where models run, saves API keys (to the OS
//! keychain, or the private credentials file), and writes `default_model` (and the
//! interface) to config.toml. The questions live here; the checks and lists behind them
//! are in `low_core::setup`, shared with the app.

use crate::auth_cmd::{self, CHATGPT, Io, LoginArgs, read_hidden};
use crate::local_cmd::{self, PullArgs};
use anyhow::bail;
use low_core::auth::record::AccountStore;
use low_core::config::{self, Config, Frontend, Paths, ProviderType, edit};
use low_core::local;
use low_core::secrets::{self, KeySource, Keys};
use low_core::setup::{self as logic, Endpoints, FetchError};
use low_local::human_mem;
use low_types::SignInState;
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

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
                    logic::set_server_binary(paths, &path)?;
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
    let suggested = logic::local_suggestions(budget);
    let fitting = &suggested.fitting;
    let mut options = Vec::new();
    let mut picks = Vec::new();
    for m in &cfg.local.models {
        options.push(format!("{} (already set up)", m.id));
        picks.push(LocalPick::Existing(m.id.clone()));
    }
    let width = fitting.iter().map(|m| m.id.len()).max().unwrap_or(0);
    for m in fitting {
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
        suggested.default.unwrap_or(0)
    } else {
        0
    };
    if suggested.too_big > 0 {
        println!(
            "\n({} larger suggested models are left out: they need more memory than this machine has)",
            suggested.too_big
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
            Some(logic::add_local_file(paths, &expand_home(&p))?)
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
            logic::install_command()
        );
    }
    Ok(Some(format!("local/{id}")))
}

/// Sign in with ChatGPT (or keep the account already signed in), then pick one of the
/// models its plan offers.
async fn setup_chatgpt(
    paths: &Paths,
    cfg: &Config,
    ep: &Endpoints,
) -> anyhow::Result<Option<String>> {
    let keys = Keys::new(paths);
    let current = AccountStore::new(keys.clone(), paths)
        .status(CHATGPT)
        .map(|(a, _)| a)
        .filter(|a| a.state == SignInState::SignedIn && a.plan_usage);
    if let Some(a) = &current {
        let who = a
            .label
            .clone()
            .unwrap_or_else(|| "your ChatGPT account".into());
        println!("\nSigned in to ChatGPT as {who}.");
        println!("(To add another account: low auth login chatgpt --as <name>)");
    } else {
        println!("\nUse your ChatGPT plan");
        println!(
            "Complete eligible AI requests in LOW with usage included in your ChatGPT plan or \
             credits balance. LOW is free and adds no charge."
        );
        let args = LoginArgs {
            provider: CHATGPT.into(),
            port: auth_cmd::auth_port()?,
            ..LoginArgs::default()
        };
        let io = Io {
            say: &auth_cmd::print_line,
            open: &low_core::open::open_url,
        };
        match auth_cmd::sign_in(
            paths,
            cfg,
            &keys,
            &ep.chatgpt,
            &args,
            io,
            auth_cmd::ctrl_c(),
        )
        .await
        {
            Ok(r) if r.account.plan_usage => {}
            Ok(_) => return Ok(None),
            Err(e) => {
                println!("{e}");
                return Ok(None);
            }
        }
    }
    let cfg = config::load_user(paths)?;
    let list = match logic::list_models(ep, &cfg, &keys, CHATGPT).await {
        Ok(l) if !l.models.is_empty() => l,
        Ok(_) => {
            println!("Your ChatGPT plan lists no models for LOW right now.");
            return Ok(None);
        }
        Err(e) => {
            println!("Could not list your plan's models: {e}");
            return Ok(None);
        }
    };
    let options: Vec<String> = list
        .models
        .iter()
        .map(|m| match &m.name {
            Some(name) if name != &m.id => format!("{name} ({})", m.id),
            _ => m.id.clone(),
        })
        .collect();
    let i = choose(
        "Which model? (your plan's models, as ChatGPT lists them)",
        &options,
        list.default.unwrap_or(0),
    )?;
    Ok(Some(format!("{CHATGPT}/{}", list.models[i].id)))
}

async fn setup_anthropic(paths: &Paths, ep: &Endpoints) -> anyhow::Result<Option<String>> {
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
    match logic::anthropic_models(&ep.anthropic, &key).await {
        Ok(_) => println!("the key works"),
        Err(FetchError::Rejected(_)) => {
            println!("warning: Anthropic rejected this key; check it with `low auth set anthropic`")
        }
        Err(_) => println!("could not check the key right now (offline?); continuing"),
    }
    let table = logic::anthropic_table("anthropic");
    let options: Vec<String> = table
        .models
        .iter()
        .map(|m| match &m.detail {
            Some(price) => format!("{:<18} {price}", m.id),
            None => m.id.clone(),
        })
        .collect();
    let i = choose("Which Claude model?", &options, table.default.unwrap_or(0))?;
    Ok(Some(format!("anthropic/{}", table.models[i].id)))
}

async fn setup_openai(paths: &Paths, ep: &Endpoints) -> anyhow::Result<Option<String>> {
    let Some(key) = ensure_key(
        paths,
        "openai",
        ProviderType::Openai,
        "https://platform.openai.com/api-keys",
    )?
    else {
        return Ok(None);
    };
    let ids = match logic::openai_models(&ep.openai, &key).await {
        Ok(ids) => {
            println!("the key works");
            ids
        }
        Err(FetchError::Rejected(_)) => {
            println!("warning: OpenAI rejected this key; check it with `low auth set openai`");
            Vec::new()
        }
        Err(_) => Vec::new(),
    };
    let ids = logic::chat_models(ids);
    Ok(pick_id("model", &ids)?.map(|m| format!("openai/{m}")))
}

async fn setup_openrouter(paths: &Paths, ep: &Endpoints) -> anyhow::Result<Option<String>> {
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
    let ids = logic::openrouter_models(&ep.openrouter)
        .await
        .unwrap_or_default();
    Ok(pick_id("model", &ids)?.map(|m| format!("openrouter/{m}")))
}

async fn setup_venice(paths: &Paths, ep: &Endpoints) -> anyhow::Result<Option<String>> {
    if ensure_key(
        paths,
        "venice",
        ProviderType::Venice,
        "https://venice.ai/settings/api",
    )?
    .is_none()
    {
        return Ok(None);
    }
    let ids: Vec<String> = logic::venice_models(&ep.venice)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    Ok(pick_id("model", &ids)?.map(|m| format!("venice/{m}")))
}

async fn setup_ollama(ep: &Endpoints) -> anyhow::Result<Option<String>> {
    let Ok(ids) = logic::ollama_models(&ep.ollama).await else {
        println!("\nOllama is not answering on 127.0.0.1:11434.");
        println!(
            "Start it (`ollama serve`), get a model (`ollama pull <model>`), then run `low setup` again."
        );
        return Ok(None);
    };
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
    if let Err(e) = logic::check_provider_id(&id) {
        bail!("{e}");
    }
    let key = read_hidden("API key, if it needs one (input hidden; Enter for none): ")?;
    let (base, ids) = logic::compatible_models(&url, Some(&key))
        .await
        .unwrap_or_else(|| (url.clone(), Vec::new()));
    if ids.is_empty() {
        println!("(could not list the server's models; type the model id)");
    }
    let Some(model) = pick_id("model", &ids)? else {
        return Ok(None);
    };
    logic::add_compatible_provider(paths, &Keys::new(paths), &id, &base, Some(&key))?;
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
        "Settings go to {}; API keys and sign-ins to the keychain or a file only you can read.",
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
        "ChatGPT plan (sign in with ChatGPT; Plus or Pro)",
        "Anthropic Claude (API key)",
        "OpenAI (API key)",
        "OpenRouter (API key; many models)",
        "Venice (API key; private, open models)",
        "Ollama, running on this computer",
        "Another OpenAI-compatible server (LM Studio, vLLM, llama-server...)",
    ]
    .map(String::from);
    let ep = Endpoints::default();
    let model = match choose("Where should LOW run models?", &options, 0)? {
        0 => setup_local(paths, &cfg, free_mib).await?,
        1 => setup_chatgpt(paths, &cfg, &ep).await?,
        2 => setup_anthropic(paths, &ep).await?,
        3 => setup_openai(paths, &ep).await?,
        4 => setup_openrouter(paths, &ep).await?,
        5 => setup_venice(paths, &ep).await?,
        6 => setup_ollama(&ep).await?,
        _ => setup_custom(paths).await?,
    };
    let Some(model) = model else {
        println!("\nNo default model was set. Run `low setup` again any time.");
        return Ok(ExitCode::SUCCESS);
    };
    logic::set_default_model(paths, &model)?;
    println!("\nDefault model: {model}");

    if crate::app_cmd::app_installed() {
        let options = [
            "terminal (hand a session to the app any time with /app)",
            "the LOW app",
        ]
        .map(String::from);
        let current = usize::from(cfg.ui.frontend == Frontend::Gui);
        let ui = choose("Which interface should `low` open?", &options, current)?;
        edit::set_string(
            paths,
            Some("ui"),
            "frontend",
            if ui == 1 { "app" } else { "tui" },
        )?;
    }
    println!("\nSaved {}", Paths::pretty(&paths.config_file()));
    println!("  start:    low");
    println!("  one-off:  low -p \"what does this project do?\"");
    println!("  check:    low doctor");
    Ok(ExitCode::SUCCESS)
}
