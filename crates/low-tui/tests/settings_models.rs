//! The model manager in the terminal (plan-tui-settings 3.15): its frames at 120 × 40 and
//! 80 × 24 (`tests/fixtures/ui/tui/frames/model-manager-*.txt`, `LOW_BLESS=1` writes them),
//! and its keys against a host that answers as `low-fx` does.

mod support;

use low_tui::settings::{AppHost, Reply, Screen, Target};
use low_types::overview::ModelsOverview;
use low_types::{JobEvent, JobId, ModelRow, ProjectId, UnfinishedJob};
use low_view::app::terminal::{Page, SessionFacts};
use low_view::app::{AppAction, Effect, ModelsView, Outcome};
use low_view::keymap::{Keymap, Platform};
use serde_json::json;
use std::sync::Mutex;
use support::{check, fixtures, frame, key};

/// A host with three local models, one running with two sessions, a catalog, a paused
/// download, and the cloud models a key gives.
#[derive(Default)]
struct ModelsHost {
    effects: Mutex<Vec<Effect>>,
}

fn overview() -> ModelsOverview {
    let plan = |w: u64, kv: u64, c: u64, ctx: u32, kv_type: &str| {
        json!({"weights_mib": w, "kv_mib": kv, "compute_mib": c, "budget_mib": 10854,
               "ctx": ctx, "kv": kv_type})
    };
    let entry = |id: &str, name: &str, about: &str, gb: f64, fit: &str, inst: bool| {
        json!({"id": id, "name": name, "about": about, "license": "Apache-2.0",
               "repo": format!("org/{id}-GGUF"), "smallest_gb": gb, "fit": fit,
               "installed": inst, "ctx": 65536})
    };
    serde_json::from_value(json!({
        "machine": {"os": "macos", "os_version": "", "arch": "aarch64", "cpu": "Apple M5",
            "cpu_threads": 10, "ram_total_mb": 16384, "ram_available_mb": 4210,
            "apple_silicon": true,
            "gpus": [{"name": "Apple M5", "backend": "metal", "total_mb": 12124,
                      "free_mb": 2770, "unified": true}],
            "budget_mb": 10854, "server_binary": "/opt/homebrew/bin/llama-server",
            "server_version": "b6123"},
        "installed": [
            {"id": "bonsai-2.5-27b", "model": "local/bonsai-2.5-27b",
             "path": "/m/prism-ml/Ternary-Bonsai-2.5-27B-GGUF/Ternary-Bonsai-2.5-27B-Q2_0.gguf",
             "bytes": 7_700_000_000u64, "fit": "fits", "ctx": 65536,
             "plan": plan(6246, 1434, 410, 65536, "q8_0")},
            {"id": "granite-4.2-8b", "model": "local/granite-4.2-8b",
             "path": "/m/ibm-granite/granite-4.2-8b-GGUF/granite-4.2-8b-Q4_K_M.gguf",
             "bytes": 6_000_000_000u64, "fit": "fits", "ctx": 65536,
             "plan": plan(1940, 900, 333, 65536, "f16")},
            {"id": "qwen3-vl-4b", "model": "local/qwen3-vl-4b",
             "path": "/m/q/qwen3-vl-4b-Q6_K.gguf",
             "bytes": 3_100_000_000u64, "fit": "fits", "ctx": 32768,
             "plan": plan(2900, 500, 300, 32768, "q8_0")}
        ],
        "running": [
            {"model": "bonsai-2.5-27b", "pid": 48211, "port": 8090, "ctx": 65536,
             "started": 0, "owned": true, "memory": plan(6246, 1434, 410, 65536, "q8_0"),
             "sessions": ["s1", "s2"], "holder": "s1", "queued": ["s2"],
             "log_tail": ["srv  update_slots: all slots are idle",
                          "srv  log_server_r: request: POST /v1/chat/completions 200"]}
        ],
        "catalog": [
            entry("granite-4.2-8b", "Granite 4.2 8B", "a small general model with tool calls",
                  3.0, "fits", true),
            entry("qwen3.5-4b", "Qwen3.5 4B", "reads images", 2.6, "fits", false),
            entry("phi-5-mini", "Phi-5 mini", "small and quick", 2.4, "fits", false),
            entry("gemma-4-26b", "Gemma 4 26B", "mixture of experts", 14.6, "no_fit", false)
        ]
    }))
    .unwrap()
}

fn rows() -> Vec<ModelRow> {
    serde_json::from_value(json!([
        {"id": "local/bonsai-2.5-27b", "name": "bonsai-2.5-27b", "provider": "local",
         "group": "Local models", "source": "local",
         "state": {"type": "ready", "data": {"port": 8090, "ctx": 65536, "owned": true}},
         "fit": "fits", "read_tps": 118.0},
        {"id": "local/granite-4.2-8b", "name": "granite-4.2-8b", "provider": "local",
         "group": "Local models", "source": "local", "state": {"type": "stopped"}},
        {"id": "local/qwen3-vl-4b", "name": "qwen3-vl-4b", "provider": "local",
         "group": "Local models", "source": "local", "state": {"type": "stopped"},
         "hint": "reads images"},
        {"id": "anthropic/claude-opus-5-5", "name": "claude-opus-5-5", "provider": "anthropic",
         "group": "Anthropic", "source": "api_key"},
        {"id": "anthropic/claude-sonnet-5", "name": "claude-sonnet-5", "provider": "anthropic",
         "group": "Anthropic", "source": "api_key"}
    ]))
    .unwrap()
}

impl AppHost for ModelsHost {
    fn run(&self, effect: Effect) -> Option<Outcome> {
        self.effects.lock().unwrap().push(effect.clone());
        Some(match effect {
            Effect::LoadModels => Outcome::Models {
                overview: Ok(Box::new(overview())),
                default_model: Some("local/granite-4.2-8b".into()),
                models_dir: "~/.local/share/low/models".into(),
            },
            Effect::LoadModelRows => Outcome::ModelRows(rows()),
            Effect::LoadDownloads => Outcome::Unfinished(vec![UnfinishedJob {
                id: JobId(7),
                spec: low_types::JobSpec::Pull {
                    spec: "phi-5-mini".into(),
                    file: None,
                },
                title: "org/phi-5-mini-GGUF: phi-5-mini-Q4_K_M.gguf".into(),
                done: 1_200_000_000,
                total: 4_600_000_000,
                error: None,
                updated: 0,
            }]),
            _ => return None,
        })
    }

    fn project(&self) -> Option<ProjectId> {
        None
    }
}

fn screen(host: &ModelsHost, view: ModelsView) -> Screen {
    let session = SessionFacts {
        title: "Fix flaky parser test".into(),
        model: "anthropic/claude-opus-5-5".into(),
        ..SessionFacts::default()
    };
    let mut s = Screen::new(Keymap::new(Platform::current()), Some(session));
    s.set_env(Default::default());
    s.set_cwd(None);
    s.open(Target::Page(Page::Models(view)), host);
    s
}

fn blessed(s: &mut Screen, name: &str, w: u16, h: u16) -> String {
    let text = frame(s, w, h);
    check(
        &fixtures()
            .join("frames")
            .join(format!("model-manager-{name}-{w}x{h}.txt")),
        &text,
    );
    text
}

fn effects(host: &ModelsHost) -> Vec<Effect> {
    std::mem::take(&mut *host.effects.lock().unwrap())
}

#[test]
fn opening_reads_the_overview_the_downloads_and_the_models_once() {
    let host = ModelsHost::default();
    let _s = screen(&host, ModelsView::Library);
    let e = effects(&host);
    for want in [
        Effect::LoadModels,
        Effect::LoadDownloads,
        Effect::LoadModelRows,
    ] {
        assert_eq!(e.iter().filter(|x| **x == want).count(), 1, "{e:?}");
    }
}

#[test]
fn the_library_at_both_sizes() {
    let host = ModelsHost::default();
    let mut s = screen(&host, ModelsView::Library);
    let wide = blessed(&mut s, "library", 120, 40);
    assert!(wide.contains("[Library 3]"), "{wide}");
    assert!(wide.contains("Memory ▕"), "{wide}");
    assert!(wide.contains("bonsai-2.5-27b"), "{wide}");
    assert!(wide.contains("granite-4.2-8b · default"), "{wide}");
    assert!(wide.contains("Anthropic · 2 models"), "{wide}");
    // The details beside the list, with the fit bar.
    assert!(
        wide.contains("✓ Fits · at 64K context · KV cache q8_0"),
        "{wide}"
    );
    let narrow = blessed(&mut s, "library", 80, 24);
    assert!(narrow.contains("llama.cpp b6123"), "{narrow}");
    assert!(narrow.contains("1 2 3 view"), "{narrow}");
}

#[test]
fn a_model_s_details_try_a_size_and_esc_goes_back() {
    let host = ModelsHost::default();
    let mut s = screen(&host, ModelsView::Library);
    s.on_key(key("enter"), &host);
    let text = blessed(&mut s, "details", 80, 24);
    assert!(text.contains("‹ Model manager   bonsai-2.5-27b"), "{text}");
    assert!(
        text.contains("█ Weights 6.1   ▓ KV cache 1.4   ▒ Compute 0.4"),
        "{text}"
    );
    assert!(text.contains("[64K]"), "{text}");
    blessed(&mut s, "details", 120, 40);
    // The context size is selected first; ← tries 32K.
    effects(&host);
    s.on_key(key("left"), &host);
    let text = frame(&mut s, 80, 24);
    assert!(text.contains("[32K]"), "{text}");
    assert!(text.contains("working it out"), "{text}");
    // The what-if waits for its pause.
    assert!(s.busy());
    assert!(effects(&host).is_empty());
    std::thread::sleep(std::time::Duration::from_millis(170));
    s.tick(&host);
    assert_eq!(
        effects(&host),
        [Effect::PlanModel {
            model: "bonsai-2.5-27b".into(),
            ctx: Some(32768),
            kv: Some("q8_0".into()),
        }]
    );
    // Stop asks first: two sessions use it.
    s.on_key(key("s"), &host);
    let text = frame(&mut s, 80, 24);
    assert!(text.contains("2 sessions use this model."), "{text}");
    s.on_key(key("n"), &host);
    assert_eq!(s.on_key(key("esc"), &host), Reply::Stay);
    let text = frame(&mut s, 80, 24);
    assert!(text.contains("[Library 3]"), "{text}");
    // Esc again leaves.
    assert_eq!(s.on_key(key("esc"), &host), Reply::Close);
}

#[test]
fn discover_at_both_sizes_and_its_search() {
    let host = ModelsHost::default();
    let mut s = screen(&host, ModelsView::Discover);
    let wide = blessed(&mut s, "discover", 120, 40);
    assert!(wide.contains("[x] Fits this computer"), "{wide}");
    assert!(
        wide.contains("1 larger model is hidden: it needs more memory than this computer has."),
        "{wide}"
    );
    blessed(&mut s, "discover", 80, 24);
    // `/` opens the search field; what is typed filters the catalog.
    s.on_key(key("/"), &host);
    for c in "phi".chars() {
        s.on_key(key(&c.to_string()), &host);
    }
    s.on_key(key("enter"), &host);
    let text = frame(&mut s, 80, 24);
    assert!(text.contains("Phi-5 mini"), "{text}");
    assert!(!text.contains("Qwen3.5 4B"), "{text}");
}

#[test]
fn activity_at_both_sizes_and_a_download_resumed() {
    let host = ModelsHost::default();
    let mut s = screen(&host, ModelsView::Activity);
    let wide = blessed(&mut s, "activity", 120, 40);
    assert!(wide.contains("Paused at 1.2 of 4.6 GB"), "{wide}");
    blessed(&mut s, "activity", 80, 24);
    effects(&host);
    s.on_key(key("p"), &host);
    let e = effects(&host);
    assert!(
        e.iter().any(|x| matches!(x, Effect::StartJob { .. })),
        "{e:?}"
    );
    // The host says it started and how far it is.
    s.on_app(
        AppAction::Done(Outcome::JobStarted {
            id: JobId(8),
            purpose: low_view::app::JobPurpose::Pull(low_types::JobSpec::Pull {
                spec: "phi-5-mini".into(),
                file: None,
            }),
        }),
        &host,
    );
    s.on_app(
        AppAction::Host(low_types::AppEvent::Job {
            id: JobId(8),
            event: JobEvent::Progress {
                done: 2_000_000_000,
                total: 4_600_000_000,
                note: "phi-5-mini-Q4_K_M.gguf".into(),
                rate: Some(14_000_000),
            },
        }),
        &host,
    );
    let text = frame(&mut s, 80, 24);
    assert!(text.contains("43 %"), "{text}");
    assert!(text.contains("2.0 of 4.6 GB · 14 MB/s"), "{text}");
    assert!(s.busy());
}

#[test]
fn ascii_draws_no_block_glyph() {
    let host = ModelsHost::default();
    let mut s = screen(&host, ModelsView::Library);
    let chrome = low_tui::settings::Chrome {
        session: true,
        ascii: true,
        ..Default::default()
    };
    s.on_key(key("enter"), &host);
    let text = low_tui::settings::frame_text(&mut s, 80, 24, &support::palette(), &chrome);
    for g in ["█", "▓", "▒", "░", "●", "✓"] {
        assert!(!text.contains(g), "{g} in\n{text}");
    }
}
