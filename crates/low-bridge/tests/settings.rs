//! Settings, preferences, themes, rules and the model overview end to end (package R2):
//! the real host on a `tokio::io::duplex` in a temporary home. config.toml edited in place
//! with its comments, a file that does not parse, custom themes with their palettes,
//! `ui.toml` shared with the terminal interface, the rule checker, and what
//! `models.overview` says about the machine, the models and the servers.

mod common;
mod fake_hub;

use common::{Client, Home};
use low_bridge::BridgeConfig;
use low_core::host::HostConfig;
use low_core::models::Machine;
use low_core::secrets::MemoryKeyStore;
use serde_json::{Value, json};
use std::sync::Arc;

fn host(home: &Home) -> Client {
    let mut cfg = HostConfig::new(home.paths.clone());
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    // An 8 GB Mac: 5461 MiB for the GPU.
    cfg.machine = Some(Machine {
        free_mib: 5461,
        about: "a test machine".into(),
    });
    Client::start_cfg(
        BridgeConfig {
            host: cfg,
            mock: None,
        },
        1 << 20,
    )
}

fn config_text(home: &Home) -> String {
    std::fs::read_to_string(home.paths.config_file()).unwrap()
}

const MINE: &str = "# My LOW settings.\n\
default_model = \"local/a\" # the usual one\n\
\n\
[context]\n\
# Warn me early.\n\
warn_pct = 60\n\
\n\
[permissions]\n\
allow = [\"read\"] # safe ones\n";

#[tokio::test]
async fn settings_set_edits_config_toml_in_place_and_reloads_it() {
    let home = Home::new("settings-set");
    home.write("home/config/config.toml", MINE);
    let mut c = host(&home);
    assert_eq!(c.hello().await["default_model"], "local/a");

    for (key, value) in [
        ("default_model", json!("anthropic/claude-sonnet-5")),
        ("context.warn_pct", json!(75)),
        // A whole number for a float is written as one.
        ("context.max_read_secs_per_result", json!(20)),
        ("permissions.allow", json!(["read", "bash(cargo test*)"])),
        ("permissions.default_mode", json!("accept-edits")),
        ("app.notify.sound", json!(true)),
        ("app.text_scale", json!(110)),
        ("default_effort", json!("high")),
        ("providers.lab.type", json!("openai-compatible")),
        ("providers.lab.base_url", json!("http://127.0.0.1:1234/v1")),
    ] {
        assert_eq!(
            c.call("settings.set", json!({"key": key, "value": value}))
                .await,
            Ok(json!({})),
            "{key}"
        );
    }
    let text = config_text(&home);
    for kept in [
        "# My LOW settings.\n",
        "default_model = \"anthropic/claude-sonnet-5\" # the usual one\n",
        "# Warn me early.\nwarn_pct = 75\n",
        "allow = [\"read\", \"bash(cargo test*)\"] # safe ones\n",
        "max_read_secs_per_result = 20.0\n",
        "[app.notify]\nsound = true\n",
    ] {
        assert!(text.contains(kept), "{kept:?} in\n{text}");
    }

    let s = c.ok("settings.get", json!({})).await;
    assert_eq!(s["exists"], true);
    assert_eq!(
        s["file"],
        home.paths.config_file().display().to_string().as_str()
    );
    assert!(s.get("error").is_none());
    let cfg = &s["config"];
    assert_eq!(cfg["default_model"], "anthropic/claude-sonnet-5");
    assert_eq!(cfg["default_effort"], "high");
    assert_eq!(cfg["context"]["warn_pct"], 75);
    assert_eq!(cfg["context"]["max_read_secs_per_result"], 20.0);
    assert_eq!(cfg["permissions"]["default_mode"], "accept-edits");
    assert_eq!(cfg["app"]["notify"]["sound"], true);
    assert_eq!(cfg["app"]["text_scale"], 110);
    // Defaults are filled in.
    assert_eq!(cfg["app"]["density"], "comfortable");
    assert_eq!(cfg["memory"]["files"], json!(["LOW.md", "AGENTS.md"]));
    assert_eq!(
        cfg["providers"]["lab"],
        json!({"type": "openai-compatible", "base_url": "http://127.0.0.1:1234/v1", "api_key_env": null, "headers": {}, "models": []})
    );
    // The host uses the new values at once.
    assert_eq!(
        c.hello().await["default_model"],
        "anthropic/claude-sonnet-5"
    );

    // Refused, and the file stays as it was.
    let before = config_text(&home);
    for (key, value, says) in [
        ("context.frobnicate", json!(1), "is not a setting"),
        ("providers.lab.api_key", json!("sk-x"), "is not a setting"),
        ("context", json!(1), "is a table"),
        ("context.warn_pct", json!("lots"), "warn_pct"),
        ("app.text_scale", json!(105), "85, 92, 100, 110, 125 or 150"),
        ("ui.theme", json!(null), "a string, a number"),
        ("ui.theme", json!({"name": "x"}), "a string, a number"),
        // A provider needs its type first.
        ("providers.other.base_url", json!("http://x"), "type"),
    ] {
        let (kind, message) = c
            .fails("settings.set", json!({"key": key, "value": value}))
            .await;
        assert_eq!(kind, "bad_params", "{key}");
        assert!(message.contains(says), "{key}: {message}");
    }
    assert_eq!(config_text(&home), before);
    c.shutdown().await;
}

/// The onboarding's server path: a custom server's model window goes into its
/// `[providers.<id>]` table as `models = [{id, context_window}]`, the other models kept.
#[tokio::test]
async fn a_server_models_window_is_set_with_model() {
    let home = Home::new("settings-model-window");
    home.write(
        "home/config/config.toml",
        "# Mine.\n[providers.lab]\ntype = \"openai-compatible\" # my box\nbase_url = \"http://127.0.0.1:1234/v1\"\n",
    );
    let mut c = host(&home);
    let set = |model: &str, tokens: u64| json!({"key": "providers.lab.models.context_window", "value": tokens, "model": model});
    assert_eq!(
        c.call("settings.set", set("qwen", 32768)).await,
        Ok(json!({}))
    );
    assert_eq!(
        c.call("settings.set", set("gemma", 8192)).await,
        Ok(json!({}))
    );
    assert_eq!(
        c.call("settings.set", set("qwen", 16384)).await,
        Ok(json!({}))
    );
    let text = config_text(&home);
    assert!(text.starts_with("# Mine.\n"), "{text}");
    assert!(text.contains("# my box"), "{text}");
    let s = c.ok("settings.get", json!({})).await;
    assert_eq!(
        s["config"]["providers"]["lab"]["models"],
        json!([
            {"id": "gemma", "context_window": 8192},
            {"id": "qwen", "context_window": 16384},
        ])
    );

    // Refused, and the file stays as it was.
    let before = config_text(&home);
    for (params, says) in [
        (
            json!({"key": "providers.lab.models.context_window", "value": 32768}),
            "`model`",
        ),
        (set("", 32768), "`model`"),
        (
            json!({"key": "providers.ghost.models.context_window", "value": 32768, "model": "qwen"}),
            "[providers.ghost]",
        ),
        (set("qwen", 1023), "from 1024 to 1048576"),
        (set("qwen", 1_048_577), "from 1024 to 1048576"),
        (
            json!({"key": "providers.lab.models.context_window", "value": "32K", "model": "qwen"}),
            "number of tokens",
        ),
        // Only that key takes a provider's model.
        (
            json!({"key": "providers.lab.base_url", "value": "http://x", "model": "qwen"}),
            "providers.<id>.models.context_window",
        ),
        // The table itself is still not a setting.
        (
            json!({"key": "providers.lab.models", "value": [1]}),
            "is not a setting",
        ),
    ] {
        let (kind, message) = c.fails("settings.set", params.clone()).await;
        assert_eq!(kind, "bad_params", "{params}");
        assert!(message.contains(says), "{params}: {message}");
    }
    assert_eq!(config_text(&home), before);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn edits_sent_together_are_all_kept() {
    let home = Home::new("settings-burst");
    home.write("home/config/config.toml", MINE);
    // No keychain: every key goes to credentials.toml, which each save writes whole.
    let cfg = HostConfig::new(home.paths.clone());
    let mut c = Client::start_cfg(
        BridgeConfig {
            host: cfg,
            mock: None,
        },
        1 << 20,
    );
    // Sent without waiting, so they run at once on the host.
    let mut ids = Vec::new();
    let flags = ["wide_transcript", "wrap_code", "reduce_motion"];
    let notify = [
        "finished",
        "needs_user",
        "failed",
        "downloads",
        "background_only",
    ];
    for f in flags {
        let p = json!({"key": format!("app.{f}"), "value": true});
        ids.push(c.send("settings.set", p).await);
    }
    for n in notify {
        let p = json!({"key": format!("app.notify.{n}"), "value": false});
        ids.push(c.send("settings.set", p).await);
    }
    let providers: Vec<String> = (1..=6).map(|i| format!("lab-{i}")).collect();
    for p in &providers {
        let key = json!({"provider": p, "key": format!("{p}-key-not-real")});
        ids.push(c.send("keys.set", key).await);
    }
    ids.push(c.send("prefs.set", json!({"show_thinking": true})).await);
    ids.push(c.send("prefs.set", json!({"theme": "low-light"})).await);
    // The replies come in whatever order the requests finish.
    let mut answered = std::collections::HashMap::new();
    while answered.len() < ids.len() {
        let g = c
            .next(common::PATIENCE)
            .await
            .expect("every request is answered");
        match g.msg["id"].as_u64() {
            Some(id) => drop(answered.insert(id, g.msg["result"].clone())),
            None => c.queue.push_back(g),
        }
    }
    for id in ids {
        assert_eq!(answered[&id], json!({}), "request {id}");
    }

    let cfg = c.ok("settings.get", json!({})).await["config"].clone();
    for f in flags {
        assert_eq!(cfg["app"][f], true, "app.{f}");
    }
    for n in notify {
        assert_eq!(cfg["app"]["notify"][n], false, "app.notify.{n}");
    }
    assert!(config_text(&home).starts_with("# My LOW settings.\n"));
    let status = c.ok("keys.status", json!({})).await;
    for p in &providers {
        let k = status["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["provider"] == *p);
        assert_eq!(
            k.map(|k| &k["source"]),
            Some(&json!("file")),
            "{p}: {status}"
        );
    }
    let prefs = low_view::UiPrefs::load(&home.paths.state.join("ui.toml"));
    assert_eq!(
        (prefs.theme.as_deref(), prefs.show_thinking),
        (Some("low-light"), true)
    );
    c.shutdown().await;
}

#[tokio::test]
async fn a_config_that_does_not_parse_is_reported_with_the_defaults() {
    let home = Home::new("settings-broken");
    home.write(
        "home/config/config.toml",
        "[context]\nwarn_pct = \"lots\"\n",
    );
    let mut c = host(&home);
    let s = c.ok("settings.get", json!({})).await;
    assert_eq!(s["exists"], true);
    let error = s["error"].as_str().unwrap();
    assert!(
        error.contains("config.toml") && error.contains("warn_pct"),
        "{error}"
    );
    assert_eq!(s["config"]["context"]["warn_pct"], 70, "the default");
    // Editing it would keep it broken: refused, untouched.
    let (kind, _) = c
        .fails(
            "settings.set",
            json!({"key": "ui.theme", "value": "low-light"}),
        )
        .await;
    assert_eq!(kind, "bad_params");
    assert_eq!(config_text(&home), "[context]\nwarn_pct = \"lots\"\n");
    c.shutdown().await;

    // A new home: no file yet, and setting a key makes one.
    let fresh = Home::new("settings-fresh");
    let mut c = host(&fresh);
    let s = c.ok("settings.get", json!({})).await;
    assert_eq!((s["exists"].as_bool(), s.get("error")), (Some(false), None));
    c.ok(
        "settings.set",
        json!({"key": "ui.theme", "value": "low-light"}),
    )
    .await;
    assert!(config_text(&fresh).contains("[ui]\ntheme = \"low-light\"\n"));
    c.shutdown().await;
}

const SUNSET: &str = "base = \"low-light\"\n[colors]\naccent = \"#ff6600\"\n";

#[tokio::test]
async fn themes_carry_their_palettes_and_prefs_choose_one() {
    let home = Home::new("settings-themes");
    home.write("home/config/themes/sunset.toml", SUNSET);
    // Named like a built-in theme's alias: never loaded, so not listed.
    home.write("home/config/themes/dark.toml", SUNSET);
    home.write(
        "home/config/themes/broken.toml",
        "[colors]\naccent = \"red\"\n",
    );
    // config.toml shows reasoning; ui.toml does not exist yet.
    home.write("home/config/config.toml", "[ui]\nshow_thinking = true\n");
    let mut c = host(&home);

    let names = c.ok("themes.list", json!({})).await;
    assert_eq!(
        names,
        json!({"names": ["low-dark", "low-light", "high-contrast", "mono", "broken", "sunset"]})
    );

    let t = c.ok("themes.get", json!({"name": "sunset"})).await;
    assert_eq!(
        (t["name"].as_str(), t["dark"].as_bool()),
        (Some("sunset"), Some(false))
    );
    assert_eq!(t["colors"]["accent"], "#ff6600");
    let light = low_view::theme::low_light();
    assert_eq!(
        t["colors"]["background"],
        light.colors.background.hex().as_str()
    );
    // The palette is what every app derives from this theme.
    let sunset = low_view::theme::parse("sunset", SUNSET).unwrap();
    let want = serde_json::to_value(low_view::Palette::resolve(&sunset)).unwrap();
    assert_eq!(t["palette"], want);
    assert_eq!(t["palette"]["base"]["accent"], "#ff6600");

    let t = c.ok("themes.get", json!({"name": "light"})).await;
    assert_eq!(t["name"], "low-light", "aliases work");
    for (name, says) in [
        ("nope", "built-in: low-dark, low-light, high-contrast, mono"),
        ("../sunset", "unknown theme"),
        ("broken", "bad colour `red`"),
    ] {
        let (kind, message) = c.fails("themes.get", json!({"name": name})).await;
        assert_eq!(kind, "bad_params");
        assert!(message.contains(says), "{name}: {message}");
    }

    // Preferences go to ui.toml, which the terminal interface reads too.
    let ui = home.paths.state.join("ui.toml");
    c.ok("prefs.set", json!({"theme": "sunset"})).await;
    let hello = c.hello().await;
    assert_eq!(hello["theme"]["name"], "sunset");
    assert_eq!(hello["theme"]["palette"], want);
    assert_eq!(hello["show_thinking"], true, "kept from config.toml");
    c.ok("prefs.set", json!({"show_thinking": false})).await;
    c.ok("prefs.set", json!({"theme": "light"})).await;
    let prefs = low_view::UiPrefs::load(&ui);
    assert_eq!(
        (prefs.theme.as_deref(), prefs.show_thinking),
        (Some("low-light"), false)
    );
    let hello = c.hello().await;
    assert_eq!(
        (
            hello["theme"]["name"].as_str(),
            hello["show_thinking"].as_bool()
        ),
        (Some("low-light"), Some(false))
    );
    let (kind, _) = c.fails("prefs.set", json!({"theme": "nope"})).await;
    assert_eq!(kind, "bad_params");
    assert_eq!(low_view::UiPrefs::load(&ui), prefs, "unchanged");
    c.shutdown().await;
}

async fn check(c: &mut Client, rule: &str) -> Value {
    c.ok("rules.check", json!({"rule": rule})).await
}

#[tokio::test]
async fn rules_check_gives_the_parsers_answer() {
    let home = Home::new("settings-rules");
    let mut c = host(&home);
    for ok in [
        "bash(cargo test*)",
        "edit(src/**)",
        "read",
        "fetch(domain:docs.rs)",
        "*",
    ] {
        assert_eq!(check(&mut c, ok).await, json!({"ok": true}), "{ok}");
    }
    assert_eq!(
        check(&mut c, "bash(cargo test").await,
        json!({"ok": false, "error": "missing `)` at the end of `bash(cargo test`"})
    );
    for (bad, says) in [
        ("", "empty"),
        ("(src/**)", "names no tool"),
        ("cargo test*", "`cargo test*` is not a tool name"),
    ] {
        let r = check(&mut c, bad).await;
        assert_eq!(r["ok"], false, "{bad}");
        assert!(r["error"].as_str().unwrap().contains(says), "{bad}: {r}");
    }
    c.shutdown().await;
}

/// A server record as llama-server's manager writes it (for the unix-only test below).
#[cfg(unix)]
fn server_record(home: &Home, id: &str, pid: u32) {
    let record = json!({
        "model_id": id, "pid": pid, "port": 41231, "api_key": "not-a-key",
        "base_url": "http://127.0.0.1:41231", "model_path": "/models/m.gguf",
        "spec_hash": "0123456789abcdef", "log": "/logs/m.log",
        "started_unix": 1795773240u64, "n_ctx": 32768
    });
    let dir = home.paths.servers_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.json")), record.to_string()).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn models_overview_describes_the_machine_the_models_and_the_servers() {
    let home = Home::new("settings-overview");
    let tiny = home.folder("models").join("tiny.gguf");
    std::fs::write(&tiny, fake_hub::model("Tiny", 32768, 400_000)).unwrap();
    // The server binary LOW would use: any file will do, it is not run with a budget given.
    let binary = std::env::current_exe().unwrap();
    let source = "https://huggingface.co/ibm-granite/granite-4.2-3b-GGUF/blob/5f0e2d1/granite-4.2-3b-Q4_K_M.gguf";
    home.write(
        "home/config/config.toml",
        &format!(
            "[local]\nserver_binary = {binary:?}\n\n\
             [[local.models]]\nid = \"tiny\"\npath = {tiny:?}\n\n\
             [[local.models]]\nid = \"granite-4.2-3b-q4_k_m\"\npath = \"/nowhere/granite-4.2-3b-Q4_K_M.gguf\"\nsource = \"{source}\"\n",
            binary = binary.display().to_string(),
            tiny = tiny.display().to_string(),
        ),
    );
    // One server this host started (its child), one it did not, one that is gone.
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    server_record(&home, "tiny", child.id());
    server_record(&home, "other", std::process::id());
    server_record(&home, "gone", 999_999);
    let mut c = host(&home);
    let o = c.ok("models.overview", json!({})).await;

    let m = &o["machine"];
    assert_eq!(m["os"], std::env::consts::OS);
    assert_eq!(m["arch"], std::env::consts::ARCH);
    assert!(m["cpu_threads"].as_u64() >= Some(1) && m["ram_total_mb"].as_u64() > Some(0));
    assert_eq!(m["budget_mb"], 5461 - 1024);
    assert_eq!(m["server_binary"], binary.display().to_string().as_str());
    assert!(m["gpus"].is_array());

    let installed = o["installed"].as_array().unwrap();
    assert_eq!(installed.len(), 2, "{o}");
    assert_eq!(
        installed[0],
        json!({
            "id": "tiny", "model": "local/tiny", "path": tiny.display().to_string(),
            "bytes": std::fs::metadata(&tiny).unwrap().len(), "fit": "fits", "ctx": 32768,
            "plan": {"weights_mib": 0, "kv_mib": 32, "compute_mib": 433, "budget_mib": 4437,
                     "ctx": 32768, "kv": "f16"}
        })
    );
    // Its file is gone: nothing to judge.
    assert_eq!(installed[1]["fit"], "unknown");
    assert_eq!(installed[1]["bytes"], 0);
    assert!(installed[1].get("ctx").is_none());
    assert_eq!(installed[1]["source"], source);

    let running: Vec<(String, bool)> = o["running"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["model"].as_str().unwrap().to_string(),
                r["owned"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        running,
        [("other".to_string(), false), ("tiny".to_string(), true)]
    );
    let tiny_server = &o["running"][1];
    assert_eq!(
        (
            tiny_server["port"].as_u64(),
            tiny_server["ctx"].as_u64(),
            tiny_server["started"].as_u64()
        ),
        (Some(41231), Some(32768), Some(1795773240))
    );
    assert_eq!(tiny_server["pid"], child.id());

    // Every catalog model, smallest first, with the quick fit guess for 4437 MiB.
    let catalog = o["catalog"].as_array().unwrap();
    assert_eq!(catalog.len(), low_core::catalog::models().len());
    let fit = |id: &str| -> (Value, Value) {
        let e = catalog.iter().find(|e| e["id"] == id).unwrap();
        (e["fit"].clone(), e["installed"].clone())
    };
    assert_eq!(fit("granite-4.2-3b"), (json!("fits"), json!(true)));
    assert_eq!(fit("bonsai-2-9b"), (json!("fits"), json!(false)));
    assert_eq!(fit("qwen3.5-4b"), (json!("tight"), json!(false)));
    assert_eq!(fit("granite-4.2-8b"), (json!("no_fit"), json!(false)));
    let sizes: Vec<f64> = catalog
        .iter()
        .map(|e| e["smallest_gb"].as_f64().unwrap())
        .collect();
    assert!(sizes.windows(2).all(|w| w[0] <= w[1]));
    // The catalog's tags and context size are the local models' own (their tests pin them).
    // internvl3-2b (1.1 GB) now sorts first; the pinned entry is found by id.
    let mut first = catalog
        .iter()
        .find(|e| e["id"] == "granite-4.2-3b")
        .unwrap()
        .clone();
    for k in ["tags", "ctx"] {
        first.as_object_mut().unwrap().remove(k);
    }
    assert_eq!(
        first,
        json!({
            "id": "granite-4.2-3b", "name": "IBM Granite 4.2 3B", "about": "dense 3B, thinking on request",
            "license": "Apache-2.0", "repo": "ibm-granite/granite-4.2-3b-GGUF", "smallest_gb": 1.5,
            "fit": "fits", "installed": true
        })
    );
    let _ = child.kill();
    let _ = child.wait();
    c.shutdown().await;
}

/// The keys in the environment that `keys.jsonl` shows: an OpenAI key there, and no
/// Anthropic or OpenRouter key, whatever the machine running the tests has.
fn key_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: done once, before the host that reads them starts; no other test here reads
    // these variables.
    ONCE.call_once(|| unsafe {
        std::env::set_var("OPENAI_API_KEY", "test-env-key-not-real");
        std::env::remove_var("ANTHROPIC_API_KEY");
        std::env::remove_var("OPENROUTER_API_KEY");
    });
}

/// The requests of `keys.jsonl`, with the answers it records.
fn keys_fixture() -> Vec<(Value, Value)> {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/bridge/keys.jsonl"),
    )
    .unwrap();
    let lines: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    lines
        .chunks(2)
        .filter(|pair| pair[0]["msg"]["method"] != "session.attach")
        .map(|pair| (pair[0]["msg"].clone(), pair[1]["msg"].clone()))
        .collect()
}

const WITH_KEYS: &str = "# My LOW settings.\n\
default_effort = \"high\" # think hard\n\
\n\
# The office proxy.\n\
[providers.work-proxy]\n\
type = \"openai-compatible\"\n\
base_url = \"http://proxy:8080/v1\"\n\
\n\
# Kept.\n\
[context]\n\
warn_pct = 60\n";

#[tokio::test]
async fn keymap_set_and_settings_unset_answer_as_keys_jsonl_and_keep_comments() {
    let home = Home::new("keymap-set");
    home.write("home/config/config.toml", WITH_KEYS);
    // What `keys.status` (request 10) shows: an Anthropic key in the keychain, an OpenAI
    // key in the environment, and the last check of each.
    key_env();
    for (provider, ok, latency, at) in [
        ("anthropic", true, Some(420), 1_795_860_000_000),
        ("openai", false, None, 1_795_773_600_000),
    ] {
        low_core::provider_state::record_check_at(&home.paths, provider, ok, latency, at).unwrap();
    }
    let mut c = host(&home);
    c.hello().await;
    c.ok(
        "keys.set",
        json!({"provider": "anthropic", "key": "sk-ant-not-real"}),
    )
    .await;
    let keymap = |hello: &Value, action: &str| {
        hello["keymap"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["action"] == action)
            .cloned()
            .unwrap()
    };
    // Every request of the fixture, answered as it records.
    for (request, answer) in keys_fixture() {
        let method = request["method"].as_str().unwrap();
        let got = c.call(method, request["params"].clone()).await;
        match answer.get("error") {
            None => assert_eq!(got, Ok(answer["result"].clone()), "{request}"),
            Some(e) => {
                let got = got.expect_err(&request.to_string());
                assert_eq!(got["kind"], e["kind"], "{request}");
                assert_eq!(got["message"], e["message"], "{request}");
            }
        }
        // After the first: the palette on ⇧⌘P alone, in config.toml and in `hello`.
        if request["id"] == 1 {
            let text = config_text(&home);
            assert!(
                text.ends_with("[keys]\n\"app.palette\" = \"cmd+shift+p\"\n"),
                "{text}"
            );
            let hello = c.hello().await;
            assert_eq!(
                keymap(&hello, "app.palette"),
                json!({"action": "app.palette", "chord": "cmd+shift+p"})
            );
        }
    }
    let text = config_text(&home);
    assert_eq!(
        text,
        "# My LOW settings.\n\n# The office proxy.\n\n# Kept.\n[context]\nwarn_pct = 60\n\n\
         [keys]\n\"tool.toggle_last\" = []\n"
    );
    let hello = c.hello().await;
    assert_eq!(keymap(&hello, "tool.toggle_last")["chord"], "");
    assert_eq!(
        keymap(&hello, "app.palette"),
        json!({"action": "app.palette", "chord": "cmd+k", "chords": ["cmd+k", "cmd+shift+p"]})
    );
    let s = c.ok("settings.get", json!({})).await;
    assert_eq!(s["config"]["default_effort"], Value::Null);
    assert_eq!(s["config"]["keys"], json!({"tool.toggle_last": []}));
    // Chords are written in the one spelling.
    c.ok(
        "keymap.set",
        json!({"action": "app.models", "chords": ["Shift+Cmd+M", "alt+cmd+m"]}),
    )
    .await;
    assert!(config_text(&home).contains("\"app.models\" = [\"cmd+shift+m\", \"cmd+alt+m\"]\n"));
    c.shutdown().await;
}

#[tokio::test]
async fn a_trusted_folders_commands_are_listed_and_sent_expanded() {
    use low_bridge::mock::{MockReply, MockScript};
    let home = Home::new("user-commands");
    home.write(
        "home/config/commands/review.md",
        "---\ndescription: review a file for bugs\nargument-hint: <file>\n---\nReview $ARGUMENTS for bugs.\n",
    );
    // A built-in name: never the user's.
    home.write("home/config/commands/plan.md", "not the built-in");
    home.write("parsekit/.low/commands/release-notes.md", "---\ndescription: draft the release notes since the last tag\n---\nDraft the release notes.");
    let folder = home.folder("parsekit");
    let echo = MockReply {
        echo: true,
        repeat: true,
        ..Default::default()
    };
    let mut c = common::Client::start(&home, MockScript::replies([echo]));
    c.hello().await;
    let (project, id) = c.new_session(&folder).await;
    let commands = |m: &common::Mirror| {
        m.state
            .commands
            .iter()
            .map(|c| (c.name.clone(), c.args.clone(), c.about.clone()))
            .collect::<Vec<_>>()
    };
    // Not trusted: only the user's own.
    let m = c.attach(&id, 50).await;
    assert_eq!(
        commands(&m),
        [(
            "/review".to_string(),
            "<file>".to_string(),
            "review a file for bugs".to_string()
        )]
    );
    let sent = c
        .ok("session.send", json!({"id": id, "text": "/release-notes"}))
        .await;
    assert_eq!(
        sent["action"], "note",
        "an untrusted folder's command is unknown"
    );

    // Trusted: the folder's too.
    c.ok("projects.update", json!({"id": project, "trusted": true}))
        .await;
    let mut m = c.attach(&id, 50).await;
    assert_eq!(
        commands(&m)
            .iter()
            .map(|c| c.0.as_str())
            .collect::<Vec<_>>(),
        ["/release-notes", "/review"]
    );
    let sent = c
        .ok(
            "session.send",
            json!({"id": id, "text": "/review src/lib.rs"}),
        )
        .await;
    assert_eq!(sent, json!({"action": "sent"}));
    c.follow(&mut m, |m| {
        !m.state.cells.is_empty() && !m.state.status.busy
    })
    .await;
    let texts: Vec<String> = (0..m.state.cells.len() as u32)
        .map(|i| m.plain(i))
        .collect();
    assert!(
        texts.iter().any(|t| t == "Review src/lib.rs for bugs."),
        "{:?} {texts:?}",
        m.kinds()
    );
    // The built-in wins.
    let sent = c
        .ok("session.send", json!({"id": id, "text": "/plan"}))
        .await;
    assert_eq!(sent, json!({"action": "sent"}));
    c.shutdown().await;
}
