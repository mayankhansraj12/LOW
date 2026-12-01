//! The model manager's page logic on the apps' own fixture state
//! (`low_view::fixtures::screen(Screen::Models)`).

#![cfg(feature = "fixtures")]

use super::*;
use crate::app::action::{AppAction, Outcome};
use crate::app::onboarding::JobPurpose;
use crate::fixtures::{DOWNLOAD, DOWNLOAD_JOB, LOCAL, Screen, screen};
use low_types::{JobEvent, JobId, JobSpec};

fn state(view: ModelsView) -> TerminalState {
    TerminalState {
        page: Page::Models(view),
        ..TerminalState::default()
    }
}

fn find<'a>(items: &'a [Item], id: &str) -> &'a Item {
    items
        .iter()
        .find(|i| i.id == id)
        .unwrap_or_else(|| panic!("no item {id} in {:#?}", ids(items)))
}

fn ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|i| i.id.as_str()).collect()
}

fn keys(item: &Item) -> String {
    item.acts.iter().map(|a| a.key).collect()
}

#[test]
fn the_library_shows_each_model_by_its_state_with_its_letters() {
    let m = screen(Screen::Models).model;
    let t = state(ModelsView::Library);
    let items = items(&m, &t);
    let title = find(&items, "head.title");
    assert_eq!(title.value, "[Library 2]   Discover    Activity 1 ");
    assert!(
        find(&items, "head.machine")
            .label
            .starts_with("This computer · Apple M5 · 16 GB memory · 10.6 GB usable for models")
    );
    assert_eq!(
        find(&items, "head.rail").value,
        "7.9 of 10.6 GB · bonsai-2.5-27b 7.9 GB"
    );
    let running = find(&items, &format!("model:{LOCAL}"));
    assert_eq!(running.label, "bonsai-2.5-27b · default");
    assert_eq!(running.value, "● Running · 8.3 GB · 64K");
    assert_eq!(running.lines, ["reads 118 tok/s · 2 sessions · 1 waiting"]);
    assert_eq!(keys(running), "sb");
    let stopped = find(&items, "model:granite-4.2-3b");
    assert_eq!(stopped.value, "○ Stopped · 2.0 GB · Fits");
    assert_eq!(stopped.lines, ["would use 3.4 of 10.6 GB at 64K context"]);
    assert_eq!(keys(stopped), "rbdx");
    assert_eq!(find(&items, "+add").kind, Kind::AddEntry);
    assert_eq!(find(&items, "cloud:Anthropic").label, "Anthropic · 1 model");
    assert!(find(&items, "foot").label.starts_with("Files are kept in "));
}

#[test]
fn stop_asks_only_when_sessions_use_the_model() {
    let mut m = screen(Screen::Models).model;
    let mut t = state(ModelsView::Library);
    let item = find(&items(&m, &t), &format!("model:{LOCAL}")).clone();
    let Step::Confirm(c) = input(&m, &mut t, &item, Input::Act('s')) else {
        panic!("Stop with sessions asks first");
    };
    assert_eq!(c.question, format!("Stop {LOCAL}?"));
    assert!(c.detail.unwrap().starts_with("2 sessions use this model."));
    assert_eq!(
        *c.then,
        Step::Do(vec![UiAction::Models(ModelsAction::Stop(LOCAL.into()))])
    );
    // No session on it: Stop at once.
    if let Some(o) = m.models.overview.as_mut() {
        o.running[0].sessions.clear();
    }
    let item = find(&items(&m, &t), &format!("model:{LOCAL}")).clone();
    assert_eq!(
        input(&m, &mut t, &item, Input::Act('s')),
        Step::Do(vec![UiAction::Models(ModelsAction::Stop(LOCAL.into()))])
    );
}

#[test]
fn remove_asks_with_the_file_s_size_and_run_and_default_go_to_the_reducer() {
    let m = screen(Screen::Models).model;
    let mut t = state(ModelsView::Library);
    let item = find(&items(&m, &t), "model:granite-4.2-3b").clone();
    let Step::Confirm(c) = input(&m, &mut t, &item, Input::Act('x')) else {
        panic!("Remove asks first");
    };
    assert_eq!(c.question, "Remove granite-4.2-3b?");
    assert_eq!(
        c.detail.as_deref(),
        Some("The 2.0 GB file is deleted from this computer.")
    );
    assert_eq!(
        input(&m, &mut t, &item, Input::Act('r')),
        Step::Do(vec![UiAction::Models(ModelsAction::Run(
            "granite-4.2-3b".into()
        ))])
    );
    assert_eq!(
        input(&m, &mut t, &item, Input::Act('d')),
        Step::Do(vec![UiAction::Models(ModelsAction::MakeDefault(
            "local/granite-4.2-3b".into()
        ))])
    );
    assert_eq!(
        input(&m, &mut t, &item, Input::Act('b')),
        Step::Do(vec![UiAction::Models(ModelsAction::Bench(
            "granite-4.2-3b".into()
        ))])
    );
}

#[test]
fn details_show_the_fit_and_the_arrows_try_a_size_that_enter_uses() {
    let m = screen(Screen::Models).model;
    let mut t = state(ModelsView::Library);
    let item = find(&items(&m, &t), &format!("model:{LOCAL}")).clone();
    assert_eq!(input(&m, &mut t, &item, Input::Enter), Step::Nothing);
    let items = items(&m, &t);
    assert_eq!(
        find(&items, "head.back").label,
        "‹ Model manager   bonsai-2.5-27b"
    );
    let mem = find(&items, "memory");
    assert_eq!(mem.value, "7.9 of 10.6 GB");
    assert_eq!(
        mem.lines[..2],
        [
            "█ Weights 5.4   ▓ KV cache 2.1   ▒ Compute 0.4   ░ Free 2.7".to_string(),
            "✓ Fits · at 64K context · KV cache q8_0".to_string(),
        ]
    );
    let ctx = find(&items, "ctx").clone();
    assert_eq!(ctx.value, "Automatic  4K  8K  16K  32K  [64K]  128K");
    assert_eq!(find(&items, "kv").value, "f16  [q8_0]  q4_0");
    // ← tries 32K: the plan is asked for (the screen waits 150 ms first).
    let step = input(&m, &mut t, &ctx, Input::Act('←'));
    assert_eq!(
        step,
        Step::Ask(Ask::Run(Effect::PlanModel {
            model: LOCAL.into(),
            ctx: Some(32768),
            kv: Some("q8_0".into()),
        }))
    );
    let items2 = super::items(&m, &t);
    assert_eq!(
        find(&items2, "ctx").value,
        "Automatic  4K  8K  16K  [32K]  64K  128K"
    );
    assert_eq!(find(&items2, "memory").lines, ["◌ working it out"]);
    let d = detail(&m, &t, find(&items2, "ctx"));
    assert_eq!(d.help, "At 32K: working it out");
    // Enter uses it: the model's own entry changes.
    assert_eq!(
        input(&m, &mut t, &ctx, Input::Enter),
        Step::Do(vec![UiAction::ChangeLocalModel {
            model: LOCAL.into(),
            change: LocalModelChange::Context(32768),
        }])
    );
    // Esc leaves the details.
    assert_eq!(input(&m, &mut t, &ctx, Input::Cancel), Step::Nothing);
    assert!(find(&super::items(&m, &t), &format!("model:{LOCAL}")).kind == Kind::Block);
}

#[test]
fn the_host_s_plan_redraws_the_bar_and_the_verdict() {
    let mut m = screen(Screen::Models).model;
    let mut t = state(ModelsView::Library);
    set(&mut t, key::DETAILS, Some(LOCAL));
    set(&mut t, key::CTX, Some("131072"));
    let plan: MemoryPlan = serde_json::from_value(serde_json::json!({
        "weights_mib": 5530, "kv_mib": 4300, "compute_mib": 900, "budget_mib": 10854,
        "ctx": 131072, "kv": "q8_0"
    }))
    .unwrap();
    m.apply(AppAction::Done(Outcome::ModelPlan {
        model: LOCAL.into(),
        ctx: Some(131072),
        plan: Ok(plan),
    }));
    let items = items(&m, &t);
    assert_eq!(
        find(&items, "memory").lines[1],
        "! Tight · at 128K context · KV cache q8_0"
    );
    let d = detail(&m, &t, find(&items, "ctx"));
    assert_eq!(d.help, "At 128K: ! Tight · would use 10.5 of 10.6 GB");
}

#[test]
fn discover_lists_the_catalog_folds_the_too_big_and_filters() {
    let m = screen(Screen::Models).model;
    let mut t = state(ModelsView::Discover);
    let items = items(&m, &t);
    assert_eq!(
        find(&items, "filters").value,
        "[x] Fits this computer  [ ] Small  [ ] Coding  [ ] Vision"
    );
    let granite = find(&items, &format!("cat:{DOWNLOAD}"));
    assert_eq!(granite.label, "▸ IBM Granite 4.2 8B");
    assert_eq!(granite.value, "Download");
    assert_eq!(granite.lines[0], "Apache-2.0 · from 3.4 GB · ✓ Fits");
    assert_eq!(
        find(&items, "cat:granite-4.2-3b").value,
        format!("✓ {}", words::INSTALLED)
    );
    assert_eq!(
        find(&items, "+too-big").label,
        "1 larger model is hidden: it needs more memory than this computer has."
    );
    // `d` downloads the recommended file at once; Enter opens the row.
    let g = granite.clone();
    assert_eq!(
        input(&m, &mut t, &g, Input::Act('d')),
        Step::Do(vec![UiAction::Models(ModelsAction::Download {
            spec: DOWNLOAD.into(),
            file: None,
        })])
    );
    assert_eq!(
        input(&m, &mut t, &g, Input::Enter),
        Step::Do(vec![UiAction::Models(ModelsAction::ToggleRow(
            DOWNLOAD.into()
        ))])
    );
    // The filters: a popup of four, a pick switches one.
    let f = find(&items, "filters").clone();
    assert!(matches!(
        input(&m, &mut t, &f, Input::Act('f')),
        Step::Edit(Editor::Choice { .. })
    ));
    input(&m, &mut t, &f, Input::Pick(0));
    input(&m, &mut t, &f, Input::Pick(3));
    assert_eq!(filters(&t), ["vision"]);
    let items = super::items(&m, &t);
    assert!(items.iter().any(|i| i.id == "nomatch"));
    let clear = find(&items, "+clear").clone();
    input(&m, &mut t, &clear, Input::Enter);
    assert!(filters(&t).is_empty());
    // A search, and a Hugging Face address.
    let search = find(&items, "search").clone();
    input(&m, &mut t, &search, Input::Text("bonsai".into()));
    let found: Vec<String> = super::items(&m, &t)
        .into_iter()
        .filter(|i| i.id.starts_with("cat:"))
        .map(|i| i.id)
        .collect();
    assert_eq!(found, [format!("cat:{LOCAL}")]);
    input(
        &m,
        &mut t,
        &search,
        Input::Text("https://huggingface.co/a/b".into()),
    );
    let lookup = find(&super::items(&m, &t), "lookup").clone();
    assert_eq!(
        input(&m, &mut t, &lookup, Input::Enter),
        Step::Do(vec![UiAction::Models(ModelsAction::LookUp("a/b".into()))])
    );
}

#[test]
fn an_open_row_lists_its_files_and_downloads_the_one_picked() {
    let mut m = screen(Screen::Models).model;
    m.apply(AppAction::Ui(UiAction::Models(ModelsAction::ToggleRow(
        DOWNLOAD.into(),
    ))));
    let t = state(ModelsView::Discover);
    let items = items(&m, &t);
    assert_eq!(
        find(&items, &format!("files:{DOWNLOAD}")).label,
        "◌ Reading the file list"
    );
    let files: RepoFilesJson = serde_json::from_value(serde_json::json!({
        "repo": "ibm-granite/granite-4.2-8b-GGUF",
        "files": [
            {"label": "granite-4.2-8b-Q4_K_M.gguf", "size": 4_900_000_000u64, "fit": "fits",
             "ctx": 32768, "kv": "q8_0"},
            {"label": "granite-4.2-8b-Q8_0.gguf", "size": 8_700_000_000u64, "fit": "tight",
             "ctx": 16384, "kv": "q4_0"}
        ],
        "recommended": 0, "target_ctx": 32768
    }))
    .unwrap();
    m.apply(AppAction::Done(Outcome::Files {
        key: DOWNLOAD.into(),
        result: Ok(files),
    }));
    let mut t = t;
    let items = super::items(&m, &t);
    let f0 = find(&items, &format!("file:{DOWNLOAD}:0"));
    assert_eq!(f0.kind, Kind::Radio(true));
    assert_eq!(
        f0.value,
        "4.9 GB · Fits · 32K context · q8_0 KV · Recommended"
    );
    let f1 = find(&items, &format!("file:{DOWNLOAD}:1")).clone();
    assert_eq!(
        input(&m, &mut t, &f1, Input::Space),
        Step::Do(vec![UiAction::Models(ModelsAction::PickFile {
            row: DOWNLOAD.into(),
            file: 1,
        })])
    );
    let dl = find(&items, &format!("dl:{DOWNLOAD}"));
    assert_eq!(dl.value, "Download 4.9 GB");
    assert_eq!(
        dl.lines,
        ["Recommended: the largest file that still runs with the full 32K context."]
    );
    let dl = dl.clone();
    assert_eq!(
        input(&m, &mut t, &dl, Input::Enter),
        Step::Do(vec![UiAction::Models(ModelsAction::Download {
            spec: DOWNLOAD.into(),
            file: Some("granite-4.2-8b-Q4_K_M.gguf".into()),
        })])
    );
}

type RepoFilesJson = low_types::overview::RepoFiles;

/// The download's row in Activity.
fn download_row(m: &AppModel, t: &TerminalState) -> Item {
    items(m, t)
        .into_iter()
        .find(|i| i.id.starts_with("act:") && i.label.contains("granite"))
        .expect("the download's row")
}

#[test]
fn a_download_s_row_runs_pauses_fails_and_finishes() {
    let mut m = screen(Screen::Models).model;
    let mut t = state(ModelsView::Activity);
    t.session = Some(super::super::SessionFacts::default());
    let spec = JobSpec::Pull {
        spec: DOWNLOAD.into(),
        file: None,
    };
    // Paused, from an earlier run.
    let row = download_row(&m, &t);
    assert_eq!(row.value, "Paused");
    assert_eq!(row.lines, ["Paused at 2.3 of 3.7 GB"]);
    assert_eq!(keys(&row), "px");
    assert_eq!(
        input(&m, &mut t, &row, Input::Act('p')),
        Step::Do(vec![UiAction::Models(ModelsAction::Resume(spec.clone()))])
    );
    // Resumed and running.
    m.apply(AppAction::Ui(UiAction::Models(ModelsAction::Resume(
        spec.clone(),
    ))));
    let job = JobId(DOWNLOAD_JOB + 1);
    m.apply(AppAction::Done(Outcome::JobStarted {
        id: job,
        purpose: JobPurpose::Pull(spec.clone()),
    }));
    m.apply(AppAction::Host(low_types::AppEvent::Job {
        id: job,
        event: crate::fixtures::download_progress(),
    }));
    let row = download_row(&m, &t);
    assert_eq!(row.value, "62 %");
    assert!(row.lines[0].starts_with("2.3 of 3.7 GB · 15 MB/s · about"));
    assert_eq!(keys(&row), "px");
    assert_eq!(
        input(&m, &mut t, &row, Input::Act('p')),
        Step::Do(vec![UiAction::Models(ModelsAction::Pause(spec.clone()))])
    );
    // Failed.
    m.apply(AppAction::Host(low_types::AppEvent::Job {
        id: job,
        event: JobEvent::Finished {
            ok: false,
            message: "The connection was lost.".into(),
            data: None,
        },
    }));
    let row = download_row(&m, &t);
    assert_eq!(row.value, "✗");
    assert_eq!(
        row.lines,
        ["The connection was lost. The part already downloaded is kept."]
    );
    assert_eq!(keys(&row), "rx");
    // Retried and finished: "Use in this session".
    m.apply(AppAction::Ui(UiAction::Models(ModelsAction::Retry(
        spec.clone(),
    ))));
    let job = JobId(DOWNLOAD_JOB + 2);
    m.apply(AppAction::Done(Outcome::JobStarted {
        id: job,
        purpose: JobPurpose::Pull(spec.clone()),
    }));
    m.apply(AppAction::Host(low_types::AppEvent::Job {
        id: job,
        event: JobEvent::Finished {
            ok: true,
            message: String::new(),
            data: Some(serde_json::json!({
                "path": "/m/granite-4.2-8b-Q4_K_M.gguf", "bytes": 3_650_722_201u64,
                "model": "local/granite-4.2-8b", "fetched": 1u64, "source": "x"
            })),
        },
    }));
    let row = download_row(&m, &t);
    assert_eq!(row.value, "✓");
    assert_eq!(
        row.lines,
        ["Finished · 3.7 GB · added as local/granite-4.2-8b"]
    );
    assert_eq!(keys(&row), "n");
    assert_eq!(
        input(&m, &mut t, &row, Input::Act('n')),
        Step::Ask(Ask::Op(low_types::Op::SetModel {
            model: "local/granite-4.2-8b".parse().unwrap(),
        }))
    );
    // `low settings` has no session: the command to start it, and `c` copies it.
    t.session = None;
    let row = download_row(&m, &t);
    assert_eq!(row.lines[1], "Start it with: low -m local/granite-4.2-8b");
    assert_eq!(
        input(&m, &mut t, &row, Input::Act('c')),
        Step::Ask(Ask::Copy("low -m local/granite-4.2-8b".into()))
    );
    assert!(items(&m, &t).iter().any(|i| i.id == "+clear"));
}

#[test]
fn views_switch_with_their_numbers_and_gguf_asks_for_a_path() {
    let m = screen(Screen::Models).model;
    let mut t = state(ModelsView::Library);
    let item = find(&items(&m, &t), &format!("model:{LOCAL}")).clone();
    assert_eq!(
        input(&m, &mut t, &item, Input::Act('2')),
        Step::Ask(Ask::Go(Page::Models(ModelsView::Discover)))
    );
    assert!(matches!(
        input(&m, &mut t, &item, Input::Act('g')),
        Step::Edit(Editor::Path { folder: false, .. })
    ));
    assert_eq!(
        input(&m, &mut t, &item, Input::Text("/m/x.gguf".into())),
        Step::Ask(Ask::Run(Effect::AddLocalModel("/m/x.gguf".into())))
    );
}

/// `tests/fixtures/ui/tui/outline-model-manager.txt`: the three views and a model's
/// details, on the apps' model manager fixture.
#[test]
fn the_outline_of_the_model_manager_is_its_views() {
    let m = screen(Screen::Models).model;
    let mut body = String::new();
    for v in ModelsView::ALL {
        let t = state(v);
        body.push_str(&format!("## {}\n", v.label()));
        body.push_str(&super::super::outline(&items(&m, &t)));
    }
    let mut t = state(ModelsView::Library);
    set(&mut t, key::DETAILS, Some(LOCAL));
    body.push_str("## Details\n");
    body.push_str(&super::super::outline(&items(&m, &t)));
    let text = format!(
        "# The terminal's model manager (plan-tui-settings 3.15), on the apps' model manager \
         state (low_view::fixtures, Screen::Models).\n# Format: low_view::outline, a view a \
         section. Written by low_view's terminal models test (LOW_BLESS=1).\n\n{body}"
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ui/tui/outline-model-manager.txt");
    if std::env::var_os("LOW_BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap_or_default(),
        text,
        "run LOW_BLESS=1 cargo test -p low-view --features fixtures terminal::models"
    );
}
