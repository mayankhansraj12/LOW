//! The model manager and the sidebar foot (ui-spec.md 6.5, 6.1.1), driven headless through
//! the reducer and the accessibility tree: the E8 checks of 12.4. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::ui::UiCache;
use low_app::ui::pages::models::{ModelsUi, fit_chip, models_page, open_details, parts};
use low_app::ui::sidebar_foot::sidebar_foot;
use low_app::ui::theme::{self, Look};
use low_app::ui::widgets::{FitChip, MemoryParts};
use low_types::overview::{Fit, InstalledModel, MemoryPlan, ModelsOverview, RunningServer};
use low_types::{JobEvent, JobId, JobSpec, OpenSession, ProjectId, SessionId};
use low_view::app::settings::{SettingsEffect, SettingsOutcome};
use low_view::app::{
    AppAction, AppModel, Effect, JobPurpose, ModelsAction, ModelsTab, OpenRow, Outcome, UiAction,
};
use std::time::Duration;

// ---------------------------------------------------------------------------------------
// Fixtures and the harness

/// The two `models.overview` answers of the bridge's pull fixture: before anything is
/// installed, and with one model installed and running.
fn fixture() -> (ModelsOverview, ModelsOverview) {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/bridge/jobs_pull.jsonl"
    );
    let text = std::fs::read_to_string(path).expect("the pull fixture");
    let mut found: Vec<ModelsOverview> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| v["msg"].get("result").cloned())
        .filter(|r| r.get("machine").is_some())
        .map(|r| serde_json::from_value(r).expect("an overview"))
        .collect();
    assert_eq!(found.len(), 2, "two overviews in the fixture");
    let second = found.pop().unwrap();
    (found.pop().unwrap(), second)
}

fn loaded(o: ModelsOverview, default: Option<&str>) -> AppModel {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Done(Outcome::Models {
        overview: Ok(Box::new(o)),
        default_model: default.map(Into::into),
        models_dir: "~/.local/share/low/models".into(),
    }));
    m
}

/// What a page test holds: the model, the page's cache, and what the clicks asked for.
struct Page {
    model: AppModel,
    cache: UiCache,
    /// The actions of the last frame, already reduced.
    actions: Vec<UiAction>,
    /// The effects every reduced action asked for, in order.
    effects: Vec<Effect>,
    foot: bool,
}

impl Page {
    fn new(model: AppModel) -> Self {
        Self {
            model,
            cache: UiCache::default(),
            actions: Vec::new(),
            effects: Vec::new(),
            foot: false,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        let mut out = Vec::new();
        if self.foot {
            ui.set_width(264.0);
            sidebar_foot(ui, &self.model, &mut out);
        } else {
            models_page(ui, &self.model, &mut self.cache, &mut out);
        }
        for a in &out {
            self.effects
                .extend(self.model.apply(AppAction::Ui(a.clone())));
        }
        self.actions.extend(out);
    }
}

fn harness(page: Page) -> Harness<'static, Page> {
    Harness::builder()
        .with_size(vec2(1180.0, 1400.0))
        .with_max_steps(12)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(|ui, p: &mut Page| p.show(ui), page)
}

fn foot(model: AppModel) -> Harness<'static, Page> {
    let mut page = Page::new(model);
    page.foot = true;
    Harness::builder()
        .with_size(vec2(264.0, 300.0))
        .with_max_steps(12)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(|ui, p: &mut Page| p.show(ui), page)
}

/// Feed the model from outside the page (host events, effect results) and draw again.
fn feed(h: &mut Harness<'_, Page>, a: AppAction) -> Vec<Effect> {
    let fx = h.state_mut().model.apply(a);
    h.run();
    fx
}

fn host_job(h: &mut Harness<'_, Page>, id: u64, event: JobEvent) -> Vec<Effect> {
    feed(
        h,
        AppAction::Host(low_types::AppEvent::Job {
            id: JobId(id),
            event,
        }),
    )
}

/// The page's words and controls in reading order: a label's text, a control's name.
fn outline(h: &Harness<'_, Page>) -> Vec<String> {
    h.root()
        .children_recursive()
        .filter_map(|n| {
            let a = n.accesskit_node();
            match a.role() {
                Role::Label => a.value(),
                Role::Button
                | Role::RadioButton
                | Role::ProgressIndicator
                | Role::Image
                | Role::Row
                | Role::Heading => a.label(),
                _ => None,
            }
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// `expected` appears in the outline in this order (other things may come between).
fn assert_outline(h: &Harness<'_, Page>, expected: &[&str]) {
    let got = outline(h);
    let mut at = 0;
    for want in expected {
        match got[at..].iter().position(|g| g == want) {
            Some(i) => at += i + 1,
            None => panic!("`{want}` is missing (after #{at}) from the outline:\n{got:#?}"),
        }
    }
}

fn count(h: &Harness<'_, Page>, role: Role, name: &str) -> usize {
    let name = name.to_string();
    h.query_all_by(move |n| n.role() == role && n.label().as_deref() == Some(name.as_str()))
        .count()
}

fn click(h: &mut Harness<'_, Page>, name: &str) {
    h.state_mut().actions.clear();
    h.state_mut().effects.clear();
    h.query_all_by_label(name)
        .next()
        .unwrap_or_else(|| panic!("no `{name}` to click:\n{:#?}", outline(h)))
        .click();
    h.run();
}

/// Choose `item` in the `more` menu of the card of `model`.
fn more(h: &mut Harness<'_, Page>, model: &str, item: &str) {
    h.state_mut().actions.clear();
    h.state_mut().effects.clear();
    {
        let card = h
            .query_all_by(|n| n.role() == Role::Group && n.label().as_deref() == Some(model))
            .next()
            .unwrap_or_else(|| panic!("no card of `{model}`"));
        let menu = card
            .children_recursive()
            .find(|n| n.accesskit_node().label().as_deref() == Some("More actions"))
            .expect("the card's More actions");
        menu.click();
    }
    h.run();
    h.query_all_by(|n| n.role() == Role::MenuItem && n.label().as_deref() == Some(item))
        .next()
        .unwrap_or_else(|| panic!("no `{item}` in the menu:\n{:#?}", outline(h)))
        .click();
    h.run();
}

/// The items of the `more` menu of the card of `model`, then the menu closed again.
fn menu_items(h: &mut Harness<'_, Page>, model: &str) -> Vec<(String, bool)> {
    {
        let card = h
            .query_all_by(|n| n.role() == Role::Group && n.label().as_deref() == Some(model))
            .next()
            .unwrap_or_else(|| panic!("no card of `{model}`"));
        card.children_recursive()
            .find(|n| n.accesskit_node().label().as_deref() == Some("More actions"))
            .expect("the card's More actions")
            .click();
    }
    h.run();
    let items = h
        .query_all_by(|n| n.role() == Role::MenuItem)
        .map(|n| {
            let a = n.accesskit_node();
            (a.label().unwrap_or_default(), !a.is_disabled())
        })
        .collect();
    h.key_press(egui::Key::Escape);
    h.run();
    items
}

fn tab(h: &mut Harness<'_, Page>, t: ModelsTab) {
    h.state_mut()
        .model
        .apply(AppAction::Ui(UiAction::Models(ModelsAction::Tab(t))));
    h.run();
}

fn pull(spec: &str, file: Option<&str>) -> JobSpec {
    JobSpec::Pull {
        spec: spec.into(),
        file: file.map(Into::into),
    }
}

const GB: u64 = 1_000_000_000;

// ---------------------------------------------------------------------------------------
// The overview fixture: the outline of Installed, Catalog, Downloads and Running

/// llama.cpp missing: the banner offers "How to install" (the command, copied) and
/// "Locate…" (the program, picked), as ui-spec.md 6.11 lists.
#[test]
fn a_missing_llama_cpp_offers_how_to_install_and_locate() {
    let (mut fresh, _) = fixture();
    fresh.machine.server_binary = None;
    let mut h = harness(Page::new(loaded(fresh, None)));
    h.run();
    assert!(
        h.query_all_by_label_contains("llama.cpp was not found")
            .next()
            .is_some()
    );
    h.get_by_label("How to install").click();
    h.run();
    assert!(
        h.state()
            .effects
            .iter()
            .any(|e| matches!(e, Effect::Copy(c) if c == low_core::setup::install_command()))
    );
    h.get_by_label("Locate\u{2026}").click();
    h.run();
    assert!(h.state().effects.contains(&Effect::PickServerBinary));
}

#[test]
fn the_overview_fixture_yields_the_outline_of_each_view() {
    let (fresh, running) = fixture();

    // Nothing installed yet.
    let mut h = harness(Page::new(loaded(fresh, None)));
    h.run();
    assert_outline(
        &h,
        &[
            "Local models",
            "This computer",
            "Apple M2 · 8 GB memory · 4.3 GB usable for models",
            "Memory",
            "Check again",
            "No local models yet",
            "Pick one from the catalog. LOW chooses the file that fits this computer.",
            "Add a .gguf file…",
            "Browse the catalog",
        ],
    );
    tab(&mut h, ModelsTab::Discover);
    // The search field and the chips, then the rows, each leading with its verdict.
    assert_outline(
        &h,
        &[
            "Add a .gguf file…",
            low_view::app::ModelsState::fits_label(false),
            "Small",
            "Coding",
            "Vision",
            "InternVL3 2B Instruct",
            "Fits",
            "from 1.1 GB",
            "Download",
            "IBM Granite 4.2 3B",
            "Fits",
            "Apache-2.0",
            "from 1.5 GB",
            "Download",
            "PrismML Ternary Bonsai 2 9B",
            "Qwen3-VL 4B Instruct",
            "Fits",
            "Qwen3.5 4B",
            "Tight",
            "Download",
            "11 larger models are hidden: they need more memory than this computer has.",
            "Show",
            "Too big",
        ],
    );
    assert_eq!(count(&h, Role::Button, "Download"), 5);
    tab(&mut h, ModelsTab::Activity);
    assert_outline(
        &h,
        &[
            "No activity yet",
            "Downloads, model loads and benchmarks appear here.",
        ],
    );

    // One model installed, the default, and running: its card, the tile, no cloud.
    let mut h = harness(Page::new(loaded(running, Some("local/granite-4.2-3b"))));
    h.run();
    assert_outline(
        &h,
        &[
            "This computer",
            "Memory",
            "granite-4.2-3b",
            "Running",
            "Stop",
            "More actions",
            "2.0 GB · Q4_K_M · 32K · default",
            "Memory",
            "Add a model",
            "Files are kept in ~/.local/share/low/models.",
        ],
    );
    assert_eq!(count(&h, Role::Button, "Run"), 0);
    assert_eq!(count(&h, Role::Heading, "Cloud"), 0, "no cloud provider");
    assert_eq!(
        menu_items(&mut h, "granite-4.2-3b"),
        [("Benchmark".into(), true), ("Details".into(), true)],
        "a running default model: no Make default, no Remove"
    );
    // "Add a model" opens "Add a model from Hugging Face" (the Mac app's tile does too);
    // Discover shows the installed model running.
    click(&mut h, "Add a model");
    assert_eq!(h.state().model.models.tab, ModelsTab::Library);
    assert!(h.state_mut().cache.get::<ModelsUi>().hf.is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    tab(&mut h, ModelsTab::Discover);
    assert_outline(
        &h,
        &[
            "IBM Granite 4.2 3B",
            "Running",
            "PrismML Ternary Bonsai 2 9B",
        ],
    );
    assert_eq!(count(&h, Role::Button, "Download"), 4);
    // Its details: the sessions using it and the server's log.
    tab(&mut h, ModelsTab::Library);
    more(&mut h, "granite-4.2-3b", "Details");
    assert_eq!(
        h.state_mut().cache.get::<ModelsUi>().detail.as_deref(),
        Some("granite-4.2-3b")
    );
    assert_outline(
        &h,
        &[
            "granite-4.2-3b",
            "Close details",
            "Memory",
            "Context size",
            "Reading",
            "Writing",
            "Server log",
            "Benchmark",
        ],
    );
    assert_eq!(count(&h, Role::Button, "Remove…"), 0, "it runs");
    click(&mut h, "Close details");
    assert_eq!(h.state_mut().cache.get::<ModelsUi>().detail, None);
}

// ---------------------------------------------------------------------------------------
// Fit bars and verdicts

fn planned(id: &str, plan: MemoryPlan, fit: Fit) -> InstalledModel {
    InstalledModel {
        id: id.into(),
        model: format!("local/{id}"),
        path: format!("/models/{id}-Q4_K_M.gguf"),
        bytes: 1_900_000_000,
        source: None,
        fit,
        ctx: Some(plan.ctx),
        plan: Some(plan),
    }
}

fn with_installed(base: &ModelsOverview, installed: Vec<InstalledModel>) -> ModelsOverview {
    let mut o = base.clone();
    o.installed = installed;
    o.running.clear();
    o
}

#[test]
fn fit_bar_segments_are_each_part_of_the_budget_rounded() {
    let (fresh, _) = fixture();
    let plan = MemoryPlan {
        weights_mib: 2150,
        kv_mib: 731,
        compute_mib: 410,
        budget_mib: 4437,
        ctx: 65536,
        kv: "q8_0".into(),
    };
    let o = with_installed(
        &fresh,
        vec![planned("granite-4.2-3b", plan.clone(), Fit::Fits)],
    );
    let mut h = harness(Page::new(loaded(o, None)));
    h.run();
    assert_outline(
        &h,
        &[
            // The buttons are read before the meta line and the bar (outline-models.txt).
            "granite-4.2-3b",
            "Fits",
            "Run",
            "More actions",
            "1.9 GB · Q4_K_M · 64K",
            "Memory",
        ],
    );
    // The thin plan bar: the track is the widest 4 pt rectangle, the segments follow it.
    let mut bars: Vec<egui::Rect> = Vec::new();
    for clipped in &h.output().shapes {
        collect_rects(&clipped.shape, &mut bars);
    }
    let thin: Vec<egui::Rect> = bars
        .into_iter()
        .filter(|r| (r.height() - 4.0).abs() < 0.01)
        .collect();
    let track = *thin
        .iter()
        .max_by(|a, b| a.width().total_cmp(&b.width()))
        .expect("a plan bar");
    let mut segments: Vec<egui::Rect> = thin
        .iter()
        .copied()
        .filter(|r| r.top() == track.top() && r.width() < track.width())
        .collect();
    segments.sort_by(|a, b| a.left().total_cmp(&b.left()));
    let p = parts(&plan);
    assert_eq!(
        p,
        MemoryParts {
            weights: 2150,
            kv_cache: 731,
            compute: 410,
            budget: 4437
        }
    );
    let expected: Vec<f32> = [p.weights, p.kv_cache, p.compute]
        .iter()
        .map(|part| (*part as f64 / p.budget as f64 * f64::from(track.width())).round() as f32)
        .collect();
    let widths: Vec<f32> = segments.iter().map(|r| r.width()).collect();
    assert_eq!(widths, expected, "track {}", track.width());
    assert_eq!(p.widths(track.width()).to_vec(), expected);
}

fn collect_rects(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
    match shape {
        egui::Shape::Rect(r) => out.push(r.rect),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_rects(s, out)),
        _ => {}
    }
}

#[test]
fn verdicts_map_to_the_three_chips() {
    assert_eq!(fit_chip(Fit::Fits), FitChip::Fits);
    assert_eq!(fit_chip(Fit::Tight), FitChip::Tight);
    assert_eq!(fit_chip(Fit::NoFit), FitChip::TooBig);
    assert_eq!(fit_chip(Fit::Unknown), FitChip::Unknown);

    // On screen: a stopped model's verdict, and the catalog's guesses.
    let (fresh, _) = fixture();
    let plan = |budget| MemoryPlan {
        weights_mib: 1000,
        kv_mib: 100,
        compute_mib: 100,
        budget_mib: budget,
        ctx: 32768,
        kv: "f16".into(),
    };
    let o = with_installed(
        &fresh,
        vec![
            planned("a", plan(4437), Fit::Fits),
            planned("b", plan(4437), Fit::Tight),
            planned("c", plan(1000), Fit::NoFit),
        ],
    );
    let mut h = harness(Page::new(loaded(o, None)));
    h.run();
    assert_outline(&h, &["a", "Fits", "b", "Tight", "c", "Too big"]);
    tab(&mut h, ModelsTab::Discover);
    click(&mut h, "Show");
    assert!(h.state().model.models.show_too_big);
    assert_outline(
        &h,
        &[
            "IBM Granite 4.2 3B",
            "Fits",
            "Qwen3.5 4B",
            "Tight",
            "IBM Granite 4.2 8B",
            "Too big",
        ],
    );
    // Shown, a model too big for this computer cannot be downloaded.
    let disabled = h
        .query_all_by_label("Download")
        .filter(|n| n.accesskit_node().is_disabled())
        .count();
    assert_eq!(disabled, 11);
}

// ---------------------------------------------------------------------------------------
// Downloads: each state from its job events, and the buttons

/// A pull started from the catalog, as the shell runs it: the effect, then the job's id.
fn start_from_catalog(h: &mut Harness<'_, Page>, nth: usize, id: u64) -> JobSpec {
    h.state_mut().effects.clear();
    h.query_all_by_label("Download")
        .nth(nth)
        .expect("a Download button")
        .click();
    h.run();
    let fx = h.state().effects.clone();
    let [Effect::StartJob { spec, purpose }] = fx.as_slice() else {
        panic!("one StartJob: {fx:?}");
    };
    assert_eq!(*purpose, JobPurpose::Pull(spec.clone()));
    feed(
        h,
        AppAction::Done(Outcome::JobStarted {
            id: JobId(id),
            purpose: purpose.clone(),
        }),
    );
    spec.clone()
}

#[test]
fn each_download_state_follows_from_its_job_events() {
    let (fresh, _) = fixture();
    let mut h = harness(Page::new(loaded(fresh, None)));
    tab(&mut h, ModelsTab::Discover);
    // The second "Download" is granite's (the first, InternVL3 2B's, reads images).
    let spec = start_from_catalog(&mut h, 1, 1);
    assert_eq!(spec, pull("granite-4.2-3b", None));
    // The row's Download is a ring while it downloads.
    assert_outline(
        &h,
        &[
            "IBM Granite 4.2 3B",
            "0 %",
            "Downloading IBM Granite 4.2 3B",
        ],
    );
    tab(&mut h, ModelsTab::Activity);

    // Downloading: finding the file, then bytes and a speed.
    assert_outline(
        &h,
        &[
            "granite-4.2-3b",
            "finding the file that fits this machine",
            "Pause",
            "Cancel",
        ],
    );
    feed(&mut h, AppAction::Tick { now: 10.0 });
    let note = "granite-4.2-3b-Q4_K_M.gguf";
    host_job(
        &mut h,
        1,
        JobEvent::Progress {
            rate: None,
            done: GB,
            total: 3_400_000_000,
            note: note.into(),
        },
    );
    feed(
        &mut h,
        AppAction::Tick {
            now: 10.0 + 1100.0 / 14.0,
        },
    );
    host_job(
        &mut h,
        1,
        JobEvent::Progress {
            rate: None,
            done: 2_100_000_000,
            total: 3_400_000_000,
            note: note.into(),
        },
    );
    assert_outline(
        &h,
        &[
            note,
            "62 %",
            "Downloading granite-4.2-3b",
            "2.1 of 3.4 GB · 14 MB/s · about 1.5 min left",
            "Pause",
            "Cancel",
        ],
    );

    // Paused: "Pause" cancels the job; the host's end leaves it resumable.
    click(&mut h, "Pause");
    assert_eq!(h.state().effects, [Effect::CancelJob(JobId(1))]);
    host_job(
        &mut h,
        1,
        JobEvent::Finished {
            ok: false,
            message: "paused; start the download again to resume".into(),
            data: None,
        },
    );
    assert_outline(&h, &[note, "Paused at 2.1 of 3.4 GB", "Resume", "Cancel"]);

    // Resume: the same spec again (the host resumes from the part it kept).
    click(&mut h, "Resume");
    assert_eq!(
        h.state().effects,
        [Effect::StartJob {
            spec: spec.clone(),
            purpose: JobPurpose::Pull(spec.clone())
        }]
    );
    feed(
        &mut h,
        AppAction::Done(Outcome::JobStarted {
            id: JobId(2),
            purpose: JobPurpose::Pull(spec.clone()),
        }),
    );
    host_job(
        &mut h,
        2,
        JobEvent::Progress {
            rate: None,
            done: 3_400_000_000,
            total: 3_400_000_000,
            note: note.into(),
        },
    );
    // Verifying: every byte is in.
    assert_outline(&h, &[note, "100 %", "Checking SHA-256"]);
    assert_eq!(count(&h, Role::Button, "Pause"), 0);

    // Finished: the model was added; the overview is read again.
    let data = serde_json::json!({"model": "local/granite-4.2-3b", "path": "/m/granite-4.2-3b-Q4_K_M.gguf",
        "bytes": 3_400_000_000u64, "fetched": 1_300_000_000u64, "source": "https://huggingface.co/x"});
    let fx = host_job(
        &mut h,
        2,
        JobEvent::Finished {
            ok: true,
            message: "added local/granite-4.2-3b".into(),
            data: Some(data),
        },
    );
    assert_eq!(fx, [Effect::LoadModels]);
    assert_outline(
        &h,
        &[
            note,
            "Finished · 3.4 GB · added as local/granite-4.2-3b",
            "Start a session",
            "Clear finished",
        ],
    );

    // Failed: the host's reason; Retry starts it again, Remove forgets it and its part.
    tab(&mut h, ModelsTab::Discover);
    let other = start_from_catalog(&mut h, 2, 3);
    assert_eq!(other, pull("bonsai-2-9b", None));
    tab(&mut h, ModelsTab::Activity);
    host_job(
        &mut h,
        3,
        JobEvent::Progress {
            rate: None,
            done: GB,
            total: 4 * GB,
            note: "b.gguf".into(),
        },
    );
    host_job(
        &mut h,
        3,
        JobEvent::Finished {
            ok: false,
            message: "connection reset by peer".into(),
            data: None,
        },
    );
    assert_outline(
        &h,
        &[
            "b.gguf",
            "25 %",
            "connection reset by peer. The part already downloaded is kept.",
            "Retry",
            "Remove",
        ],
    );
    click(&mut h, "Retry");
    assert_eq!(
        h.state().effects,
        [Effect::StartJob {
            spec: other.clone(),
            purpose: JobPurpose::Pull(other.clone())
        }]
    );
    feed(
        &mut h,
        AppAction::Done(Outcome::JobStarted {
            id: JobId(4),
            purpose: JobPurpose::Pull(other.clone()),
        }),
    );
    host_job(
        &mut h,
        4,
        JobEvent::Finished {
            ok: false,
            message: "connection reset by peer".into(),
            data: None,
        },
    );
    click(&mut h, "Remove");
    assert_eq!(h.state().effects, [Effect::DiscardJob(JobId(4))]);
    assert!(h.state().model.models.download(&other).is_none());

    // Clear finished.
    click(&mut h, "Clear finished");
    assert_outline(&h, &["No activity yet"]);
}

#[test]
fn cancel_stops_the_job_and_the_row_goes_away() {
    let (fresh, _) = fixture();
    let mut h = harness(Page::new(loaded(fresh, None)));
    tab(&mut h, ModelsTab::Discover);
    let spec = start_from_catalog(&mut h, 1, 7);
    tab(&mut h, ModelsTab::Activity);
    click(&mut h, "Cancel");
    assert_eq!(h.state().effects, [Effect::CancelJob(JobId(7))]);
    host_job(
        &mut h,
        7,
        JobEvent::Finished {
            ok: false,
            message: "cancelled".into(),
            data: None,
        },
    );
    assert!(h.state().model.models.download(&spec).is_none());
    assert_outline(&h, &["No activity yet"]);

    // A download left unfinished by an earlier run comes back paused; Cancel forgets it.
    feed(
        &mut h,
        AppAction::Done(Outcome::Unfinished(vec![low_types::UnfinishedJob {
            id: JobId(2),
            spec: pull("ibm-granite/granite-4.2-8b-GGUF", Some("Q4_K_M")),
            title: "ibm-granite/granite-4.2-8b-GGUF: granite-4.2-8b-Q4_K_M.gguf".into(),
            done: 104_857_600,
            total: 4_900_000_000,
            error: None,
            updated: 0,
        }])),
    );
    assert_outline(
        &h,
        &[
            "granite-4.2-8b-Q4_K_M.gguf",
            "2 %",
            "Paused at 105 MB of 4.9 GB",
            "Resume",
            "Cancel",
        ],
    );
    click(&mut h, "Cancel");
    assert!(h.state().effects.is_empty(), "nothing runs");
    assert_outline(&h, &["No activity yet"]);
}

#[test]
fn the_catalog_reads_a_rows_files_and_downloads_the_picked_one() {
    let (fresh, _) = fixture();
    let mut h = harness(Page::new(loaded(fresh, None)));
    tab(&mut h, ModelsTab::Discover);
    click(&mut h, "PrismML Ternary Bonsai 2 9B");
    assert_eq!(
        h.state().effects,
        [Effect::ListFiles {
            key: "bonsai-2-9b".into(),
            spec: "bonsai-2-9b".into()
        }]
    );
    assert_outline(
        &h,
        &[
            "PrismML Ternary Bonsai 2 9B",
            "Checking",
            "Reading the file list",
        ],
    );
    let files = low_types::overview::RepoFiles {
        repo: "prism-ml/Ternary-Bonsai-2-9B-gguf".into(),
        files: vec![
            low_types::overview::RepoFile {
                label: "Ternary-Bonsai-2-9B-Q2_0.gguf".into(),
                size: 2_000_000_000,
                fit: Fit::Fits,
                ctx: Some(65536),
                kv: None,
            },
            low_types::overview::RepoFile {
                label: "Ternary-Bonsai-2-9B-Q4_0.gguf".into(),
                size: 4_800_000_000,
                fit: Fit::Tight,
                ctx: Some(32768),
                kv: Some("q8_0".into()),
            },
        ],
        recommended: Some(0),
        target_ctx: Some(65536),
    };
    feed(
        &mut h,
        AppAction::Done(Outcome::Files {
            key: "bonsai-2-9b".into(),
            result: Ok(files),
        }),
    );
    assert_outline(
        &h,
        &[
            "Ternary-Bonsai-2-9B-Q2_0.gguf",
            "Recommended",
            "Ternary-Bonsai-2-9B-Q4_0.gguf",
            "Download 2.0 GB",
            "Recommended: the largest file that still runs with the full 64K context.",
        ],
    );
    click(&mut h, "Ternary-Bonsai-2-9B-Q4_0.gguf");
    click(&mut h, "Download 4.8 GB");
    let spec = pull(
        "prism-ml/Ternary-Bonsai-2-9B-gguf",
        Some("Ternary-Bonsai-2-9B-Q4_0.gguf"),
    );
    assert_eq!(
        h.state().effects,
        [Effect::StartJob {
            spec: spec.clone(),
            purpose: JobPurpose::Pull(spec)
        }]
    );
}

// ---------------------------------------------------------------------------------------
// Installed and Running: run, stop, make default

#[test]
fn model_buttons_run_stop_and_make_default() {
    let (fresh, running) = fixture();
    let plan = MemoryPlan {
        weights_mib: 1900,
        kv_mib: 600,
        compute_mib: 400,
        budget_mib: 4437,
        ctx: 32768,
        kv: "f16".into(),
    };
    let stopped = with_installed(&fresh, vec![planned("granite-4.2-3b", plan, Fit::Fits)]);
    let mut h = harness(Page::new(loaded(stopped.clone(), None)));
    h.run();
    assert_eq!(
        menu_items(&mut h, "granite-4.2-3b"),
        [
            ("Benchmark".into(), true),
            ("Make default".into(), true),
            ("Details".into(), true),
            ("Remove…".into(), true)
        ]
    );
    more(&mut h, "granite-4.2-3b", "Make default");
    // Through Settings, which writes `default_model` and says what it did.
    let set = |key: &str, value: serde_json::Value| (key.to_string(), value);
    let (key, value) = set("default_model", "local/granite-4.2-3b".into());
    assert_eq!(
        h.state().effects,
        [Effect::Settings(SettingsEffect::Set {
            key: key.clone(),
            value: value.clone()
        })]
    );
    feed(
        &mut h,
        AppAction::Done(Outcome::Settings(SettingsOutcome::Saved {
            key,
            value,
            result: Ok(()),
        })),
    );
    let toast = h.state().model.toasts.back().cloned().expect("a toast");
    assert_eq!(
        toast.text,
        "granite-4.2-3b is the default for new sessions."
    );
    assert_eq!(toast.action, None, "no session on screen to switch");
    assert_outline(
        &h,
        &[
            "granite-4.2-3b",
            "Fits",
            "Run",
            "1.9 GB · Q4_K_M · 32K · default",
        ],
    );
    assert!(
        !menu_items(&mut h, "granite-4.2-3b")
            .iter()
            .any(|(l, _)| l == "Make default")
    );

    click(&mut h, "Run");
    assert_eq!(
        h.state().effects,
        [Effect::RunModel("granite-4.2-3b".into())]
    );
    assert_outline(&h, &["granite-4.2-3b", "Loading", "Cancel", "More actions"]);
    assert_eq!(count(&h, Role::Button, "Run"), 0);
    // It could not start: why, and Try again.
    let fx = feed(
        &mut h,
        AppAction::Done(Outcome::Server {
            model: "granite-4.2-3b".into(),
            started: true,
            result: Err("llama-server not found".into()),
        }),
    );
    assert_eq!(fx, [Effect::LoadModels]);
    assert_outline(
        &h,
        &[
            "granite-4.2-3b",
            "Could not load",
            "Try again",
            "More actions",
            "1.9 GB · Q4_K_M · 32K · default",
            "llama-server not found",
        ],
    );
    click(&mut h, "Try again");
    assert_eq!(
        h.state().effects,
        [Effect::RunModel("granite-4.2-3b".into())]
    );
    // It runs: the overview says so.
    feed(
        &mut h,
        AppAction::Done(Outcome::Server {
            model: "granite-4.2-3b".into(),
            started: true,
            result: Ok(()),
        }),
    );
    feed(
        &mut h,
        AppAction::Done(Outcome::Models {
            overview: Ok(Box::new(running.clone())),
            default_model: Some("local/granite-4.2-3b".into()),
            models_dir: "~/.local/share/low/models".into(),
        }),
    );
    assert_outline(&h, &["granite-4.2-3b", "Running", "Stop", "More actions"]);
    more(&mut h, "granite-4.2-3b", "Details");
    assert_eq!(
        h.state_mut().cache.get::<ModelsUi>().detail.as_deref(),
        Some("granite-4.2-3b")
    );
    click(&mut h, "Close details");
    click(&mut h, "Stop");
    assert_eq!(
        h.state().effects,
        [Effect::StopModel("granite-4.2-3b".into())]
    );

    // With a session on it, Stop asks first.
    let mut m = loaded(running, Some("local/granite-4.2-3b"));
    m.open.push(OpenRow {
        id: SessionId("s1".into()),
        project: ProjectId("p".into()),
        model: "local/granite-4.2-3b".into(),
        live: true,
        title: Some("Fix flaky parser test".into()),
        draft: false,
    });
    let mut page = Page::new(m);
    open_details(&mut page.cache, "local/granite-4.2-3b");
    let mut h = harness(page);
    tab(&mut h, ModelsTab::Library);
    assert_outline(
        &h,
        &[
            "granite-4.2-3b",
            "Stop",
            "More actions",
            "1 session",
            "Sessions using this model",
            "Fix flaky parser test",
            "Server log",
        ],
    );
    click(&mut h, "Close details");
    click(&mut h, "Stop");
    assert!(h.state().effects.is_empty(), "asks first");
    assert_outline(
        &h,
        &[
            "1 session uses this model. If it is answering, it stops; otherwise it loads the \
             model again on its next message.",
        ],
    );
    let stops: Vec<_> = h.query_all_by_label("Stop").collect();
    stops.last().unwrap().click();
    h.run();
    assert_eq!(
        h.state().effects,
        [Effect::StopModel("granite-4.2-3b".into())]
    );
}

#[test]
fn start_a_session_opens_one_with_the_downloaded_model() {
    let (fresh, _) = fixture();
    let mut m = loaded(fresh, None);
    m.projects.push(low_types::Project {
        scratch: false,
        broad: None,
        id: ProjectId("p".into()),
        name: "api-server".into(),
        path: "/code/api-server".into(),
        last_opened: 0,
        pinned: false,
        trusted: true,
        trust_pending: false,
        missing: false,
    });
    let mut h = harness(Page::new(m));
    tab(&mut h, ModelsTab::Discover);
    start_from_catalog(&mut h, 1, 1);
    tab(&mut h, ModelsTab::Activity);
    let data = serde_json::json!({"model": "local/granite-4.2-3b", "path": "/m/g.gguf",
        "bytes": 2_000_000_000u64, "fetched": 2_000_000_000u64, "source": "x"});
    host_job(
        &mut h,
        1,
        JobEvent::Finished {
            ok: true,
            message: "added".into(),
            data: Some(data),
        },
    );
    click(&mut h, "Start a session");
    assert_eq!(
        h.state().effects,
        [Effect::Open(OpenSession::New {
            profile: None,
            project: ProjectId("p".into()),
            model: Some("local/granite-4.2-3b".into())
        })]
    );
}

// ---------------------------------------------------------------------------------------
// The sidebar foot follows jobs and servers

fn foot_line(h: &Harness<'_, Page>) -> Option<(String, String)> {
    let n = h
        .query_all_by(|n| {
            n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Local model "))
        })
        .next()?;
    let a = n.accesskit_node();
    Some((
        a.label().unwrap_or_default(),
        a.description().unwrap_or_default(),
    ))
}

#[test]
fn the_sidebar_foot_follows_jobs_and_servers() {
    let (fresh, running) = fixture();
    // No local model: only the navigation rows. The foot asks for nothing: starting the
    // app reads no overview.
    let mut h = foot(AppModel::new(true));
    h.run();
    assert_eq!(foot_line(&h), None);
    assert_eq!(h.state().effects, []);
    assert_outline(&h, &["Local models", "Settings"]);
    feed(
        &mut h,
        AppAction::Done(Outcome::Models {
            overview: Ok(Box::new(fresh.clone())),
            default_model: None,
            models_dir: String::new(),
        }),
    );
    assert_eq!(foot_line(&h), None);

    // Installed and stopped; then loading; then running.
    let plan = MemoryPlan {
        weights_mib: 1900,
        kv_mib: 600,
        compute_mib: 400,
        budget_mib: 4437,
        ctx: 32768,
        kv: "f16".into(),
    };
    let stopped = with_installed(&fresh, vec![planned("granite-4.2-3b", plan, Fit::Fits)]);
    let models = |o: ModelsOverview| {
        AppAction::Done(Outcome::Models {
            overview: Ok(Box::new(o)),
            default_model: Some("local/granite-4.2-3b".into()),
            models_dir: String::new(),
        })
    };
    feed(&mut h, models(stopped.clone()));
    let line = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
    assert_eq!(
        foot_line(&h),
        line(
            "Local model granite-4.2-3b",
            "Stopped · starts when a session needs it"
        )
    );
    feed(
        &mut h,
        AppAction::Ui(UiAction::Models(ModelsAction::Run("granite-4.2-3b".into()))),
    );
    assert_eq!(foot_line(&h), line("Local model granite-4.2-3b", "Loading"));
    feed(
        &mut h,
        AppAction::Done(Outcome::Server {
            model: "granite-4.2-3b".into(),
            started: true,
            result: Err("out of memory".into()),
        }),
    );
    assert_eq!(
        foot_line(&h),
        line("Local model granite-4.2-3b", "Could not load")
    );
    feed(
        &mut h,
        AppAction::Done(Outcome::Server {
            model: "granite-4.2-3b".into(),
            started: true,
            result: Ok(()),
        }),
    );
    feed(&mut h, models(running.clone()));
    assert_eq!(foot_line(&h), line("Local model granite-4.2-3b", "Ready"));
    // Its row opens the model manager on Running.
    h.state_mut().effects.clear();
    click(&mut h, "Local model granite-4.2-3b");
    assert_eq!(
        h.state().actions,
        [UiAction::Models(ModelsAction::Open(ModelsTab::Library))]
    );
    assert_eq!(h.state().model.models.tab, ModelsTab::Library);

    // Two running.
    let mut two = running.clone();
    two.running.push(RunningServer {
        model: "bonsai-2-9b".into(),
        port: 41232,
        pid: 2,
        ..running.running[0].clone()
    });
    feed(&mut h, models(two));
    assert_eq!(
        foot_line(&h),
        line(
            "Local model granite-4.2-3b, bonsai-2-9b",
            "2 models running"
        )
    );

    // llama.cpp missing.
    let mut missing = stopped.clone();
    missing.machine.server_binary = None;
    feed(&mut h, models(missing));
    assert_eq!(
        foot_line(&h),
        line("Local model granite-4.2-3b", "llama.cpp not found")
    );

    // Downloads: one transfers row, with a count and the share done of them all; it
    // opens a tray of them, which leads to Activity.
    for (i, name) in ["granite-4.2-8b", "gemma-4-e4b", "qwen3.5-4b"]
        .iter()
        .enumerate()
    {
        let id = 10 + i as u64;
        let fx = feed(
            &mut h,
            AppAction::Ui(UiAction::Models(ModelsAction::Download {
                spec: (*name).into(),
                file: None,
            })),
        );
        let [Effect::StartJob { purpose, .. }] = fx.as_slice() else {
            panic!("{fx:?}")
        };
        feed(
            &mut h,
            AppAction::Done(Outcome::JobStarted {
                id: JobId(id),
                purpose: purpose.clone(),
            }),
        );
        host_job(
            &mut h,
            id,
            JobEvent::Progress {
                rate: None,
                done: 62,
                total: 100,
                note: format!("{name}.gguf"),
            },
        );
    }
    assert_outline(
        &h,
        &["Local model granite-4.2-3b", "Downloads", "Local models"],
    );
    let row = h.get_by_role_and_label(Role::Button, "Downloads");
    assert_eq!(
        row.accesskit_node().description().as_deref(),
        Some("3 downloads · 62 %")
    );
    assert_eq!(count(&h, Role::Button, "qwen3.5-4b"), 0, "no row each");
    click(&mut h, "Downloads");
    assert!(h.state().actions.is_empty(), "the tray needs no route");
    assert_outline(
        &h,
        &[
            "granite-4.2-8b.gguf",
            "62 %",
            "Pause",
            "Cancel",
            "gemma-4-e4b.gguf",
            "qwen3.5-4b.gguf",
            "Show in Activity",
        ],
    );
    let pause = h.query_all_by_label("Pause").next().unwrap();
    pause.click();
    h.run();
    assert_eq!(h.state().effects, [Effect::CancelJob(JobId(10))]);
    click(&mut h, "Show in Activity");
    assert_eq!(h.state().model.models.tab, ModelsTab::Activity);
    // One fails: two run.
    host_job(
        &mut h,
        10,
        JobEvent::Finished {
            ok: false,
            message: "connection reset".into(),
            data: None,
        },
    );
    let row = h.get_by_role_and_label(Role::Button, "Downloads");
    assert_eq!(
        row.accesskit_node().description().as_deref(),
        Some("2 downloads · 62 %")
    );
}

// ---------------------------------------------------------------------------------------

#[test]
fn the_page_goes_idle() {
    let (_, running) = fixture();
    let mut h = harness(Page::new(loaded(running, None)));
    for t in ModelsTab::ALL {
        tab(&mut h, t);
        h.run();
        let delay = h
            .output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(Duration::MAX);
        assert_eq!(delay, Duration::MAX, "{t:?} asks for no more frames");
    }
}

// ---------------------------------------------------------------------------------------
// The foot from the models to choose, and Stop

fn local_row(id: &str, state: Option<low_types::LocalState>) -> low_types::ModelRow {
    low_types::ModelRow {
        hint: None,
        id: format!("local/{id}"),
        name: id.into(),
        provider: "local".into(),
        group: "Local models".into(),
        source: low_types::ModelRowSource::Local,
        state,
        fit: None,
        read_tps: None,
    }
}

#[test]
fn the_foot_reads_the_models_to_choose_and_stops_a_running_model() {
    let ready = low_types::LocalState::Ready {
        port: 41231,
        ctx: 32768,
        owned: true,
    };
    let mut m = AppModel::new(true);
    m.apply(AppAction::Done(Outcome::ModelRows(vec![
        local_row("granite-4.2-3b", Some(ready)),
        local_row("bonsai-2-9b", None),
    ])));
    let mut h = foot(m);
    h.run();
    assert_eq!(h.state().effects, [], "no overview");
    assert_eq!(
        foot_line(&h),
        Some(("Local model granite-4.2-3b".into(), "Ready".into()))
    );
    // No session uses it: Stop stops at once.
    click(&mut h, "Stop model");
    assert_eq!(
        h.state().effects,
        [Effect::StopModel("granite-4.2-3b".into())]
    );
    assert_eq!(count(&h, Role::Button, "Stop model"), 0, "stopping");
    feed(
        &mut h,
        AppAction::Host(low_types::AppEvent::Server {
            model: "granite-4.2-3b".into(),
            state: low_types::LocalState::Stopped,
        }),
    );
    assert_eq!(
        foot_line(&h),
        Some((
            "Local model granite-4.2-3b".into(),
            "Stopped · starts when a session needs it".into()
        ))
    );

    // Running again, with two sessions on it: Stop asks first.
    feed(
        &mut h,
        AppAction::Host(low_types::AppEvent::Server {
            model: "granite-4.2-3b".into(),
            state: ready_again(),
        }),
    );
    for n in ["a", "b"] {
        h.state_mut().model.open.push(OpenRow {
            id: SessionId(n.into()),
            project: ProjectId("p".into()),
            model: "local/granite-4.2-3b".into(),
            live: true,
            title: None,
            draft: false,
        });
    }
    h.run();
    click(&mut h, "Stop model");
    assert_eq!(h.state().effects, [], "it asks first");
    let q = "2 sessions use this model. One that is answering stops; the others load it \
             again on their next message.";
    assert!(h.query_by_label(q).is_some() || h.query_by_value(q).is_some());
    click(&mut h, "Stop");
    assert_eq!(
        h.state().effects,
        [Effect::StopModel("granite-4.2-3b".into())]
    );
}

fn ready_again() -> low_types::LocalState {
    low_types::LocalState::Ready {
        port: 41232,
        ctx: 32768,
        owned: true,
    }
}

#[test]
fn benchmark_measures_a_model_and_shows_its_speeds() {
    let (_, running) = fixture();
    let mut h = harness(Page::new(loaded(running, Some("local/granite-4.2-3b"))));
    h.run();
    more(&mut h, "granite-4.2-3b", "Benchmark");
    let spec = JobSpec::Bench {
        model: "granite-4.2-3b".into(),
    };
    assert_eq!(
        h.state().effects,
        [Effect::StartJob {
            spec: spec.clone(),
            purpose: JobPurpose::Pull(spec.clone()),
        }]
    );
    // While it measures, Benchmark cannot be chosen again.
    assert!(
        menu_items(&mut h, "granite-4.2-3b").contains(&("Benchmark".into(), false)),
        "disabled while it measures"
    );
    feed(
        &mut h,
        AppAction::Done(Outcome::JobStarted {
            id: JobId(5),
            purpose: JobPurpose::Pull(spec.clone()),
        }),
    );
    // Activity says it measures.
    tab(&mut h, ModelsTab::Activity);
    assert_outline(
        &h,
        &[
            "Benchmark of granite-4.2-3b",
            "Measuring how fast it reads and writes",
        ],
    );
    host_job(
        &mut h,
        5,
        JobEvent::Finished {
            ok: true,
            message: "Input 412.5 tokens a second, output 18.4".into(),
            data: Some(serde_json::json!({
                "model": "granite-4.2-3b", "read_tps": 412.5, "gen_tps": 18.4
            })),
        },
    );
    assert_outline(
        &h,
        &[
            "Benchmark of granite-4.2-3b",
            "Input 413 tok/s · Output 18.4 tok/s",
        ],
    );
    // The card's facts, and the detail panel's last speeds.
    tab(&mut h, ModelsTab::Library);
    assert_outline(
        &h,
        &[
            "granite-4.2-3b",
            "More actions",
            "reads 413 tok/s · writes 18.4 tok/s",
        ],
    );
    more(&mut h, "granite-4.2-3b", "Details");
    assert_outline(&h, &["Reading", "413 tok/s", "Writing", "18.4 tok/s"]);
    click(&mut h, "Close details");
    // Chosen again it measures again.
    more(&mut h, "granite-4.2-3b", "Benchmark");
    assert_eq!(h.state().effects.len(), 1);
}

/// "Remove…" on a stopped model asks first, in a dialog that names the model and its file's
/// size, then removes it (ui-spec.md 6.5).
#[test]
fn remove_asks_then_removes_the_model_and_its_file() {
    let (fresh, _) = fixture();
    let plan = MemoryPlan {
        weights_mib: 2150,
        kv_mib: 731,
        compute_mib: 410,
        budget_mib: 4437,
        ctx: 65536,
        kv: "q8_0".into(),
    };
    let o = with_installed(&fresh, vec![planned("granite-4.2-3b", plan, Fit::Fits)]);
    let mut page = Page::new(loaded(o, None));
    page.model.route = low_view::app::Route::Models(low_view::app::ModelsView::Library);
    let mut h = Harness::builder()
        .with_size(vec2(1180.0, 900.0))
        .with_max_steps(12)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, p: &mut Page| {
                let out = low_app::ui::frame(ui, &p.model, &mut p.cache, None);
                for a in &out {
                    p.effects.extend(p.model.apply(AppAction::Ui(a.clone())));
                }
                p.actions.extend(out);
            },
            page,
        );
    h.run();
    h.get_by_label("More actions").click();
    h.run();
    h.get_by_role_and_label(Role::MenuItem, "Remove…").click();
    h.run();
    assert!(h.state().effects.is_empty(), "nothing is removed yet");
    assert!(h.query_by_label("Remove granite-4.2-3b?").is_some());
    let size = low_view::format::bytes(1_900_000_000);
    let words = format!("The {size} file is deleted from this computer.");
    assert!(h.query_by_label(&words).is_some(), "{words}");
    h.get_by_role_and_label(Role::Button, "Remove").click();
    h.run();
    assert_eq!(
        h.state().effects,
        [Effect::DeleteModel("granite-4.2-3b".into())]
    );
    assert!(h.query_by_label("Remove granite-4.2-3b?").is_none());
}

/// In low-memory mode, a stopped model whose plan leaves less than 1 GB of the memory
/// available has a warning banner on its card (10.3, 12.7); not outside the mode, and not
/// while it runs.
#[test]
fn low_memory_mode_warns_on_a_model_that_leaves_less_than_1_gb() {
    let (_, running) = fixture();
    let words = "This model leaves 611 MB for everything else. LOW and other applications may \
                 become slow.";
    // The fixture's granite plans 2,949 MB; 3,560 MB available leaves 611.
    let mut stopped = running.clone();
    stopped.running.clear();
    stopped.machine.ram_available_mb = 3560;
    let page = |o: ModelsOverview, low_memory: bool| {
        Harness::builder()
            .with_size(vec2(1180.0, 1400.0))
            .with_max_steps(12)
            .with_context_setup(move |ctx| {
                let mut look = Look::new(&low_view::theme::low_dark());
                look.low_memory = low_memory;
                theme::apply(ctx, look)
            })
            .build_ui_state(|ui, p: &mut Page| p.show(ui), Page::new(loaded(o, None)))
    };
    let mut h = page(stopped.clone(), true);
    h.run();
    let banner = h.get_by_role_and_label(Role::Alert, words);
    // Drawn just above the card's title, in reading order right before its group.
    let title = h
        .query_all_by_label("granite-4.2-3b")
        .find(|n| n.accesskit_node().role() == Role::Label)
        .expect("the card's title");
    let gap = title.rect().top() - banner.rect().bottom();
    assert!((0.0..=24.0).contains(&gap), "on its card: {gap}");
    let order: Vec<(Role, String)> = h
        .root()
        .children_recursive()
        .map(|n| n.accesskit_node())
        .filter(|a| matches!(a.role(), Role::Alert | Role::Group))
        .map(|a| (a.role(), a.label().unwrap_or_default()))
        .collect();
    let at = order.iter().position(|(r, _)| *r == Role::Alert).unwrap();
    assert_eq!(
        order.get(at + 1),
        Some(&(Role::Group, "granite-4.2-3b".to_string())),
        "read just before its card: {order:?}"
    );

    // Outside low-memory mode: no banner.
    let mut h = page(stopped.clone(), false);
    h.run();
    assert!(h.query_by_label(words).is_none());

    // Running: no banner.
    let mut busy = running.clone();
    busy.machine.ram_available_mb = 3560;
    let mut h = page(busy, true);
    h.run();
    assert!(h.query_by_label(words).is_none());

    // Enough left: no banner.
    let mut roomy = stopped;
    roomy.machine.ram_available_mb = 3973;
    let mut h = page(roomy, true);
    h.run();
    assert!(h.query_all_by_role(Role::Alert).next().is_none());
}

// ---------------------------------------------------------------------------------------
// The load sequence on a card, Discover's search and chips, the detail panel's plan

fn repaint_delay(h: &Harness<'_, Page>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

fn stage(
    s: low_types::LoadStage,
    progress: Option<f32>,
    eta_ms: Option<u64>,
) -> low_types::LocalState {
    low_types::LocalState::Loading {
        needed_mib: None,
        budget_mib: None,
        stage: Some(s),
        progress,
        eta_ms,
        parts: Some(low_types::LoadParts {
            weights_mib: 1900,
            kv_mib: 600,
            compute_mib: 400,
        }),
    }
}

/// The node of the load sequence's words ("Loading granite-4.2-3b") and what it says.
fn load_words(h: &Harness<'_, Page>) -> Option<String> {
    h.query_all_by(|n| {
        n.role() == Role::ProgressIndicator
            && n.label().as_deref() == Some("Loading granite-4.2-3b")
    })
    .next()
    .map(|n| n.accesskit_node().value().unwrap_or_default())
}

/// The card's memory bar's spoken value.
fn card_memory(h: &Harness<'_, Page>) -> String {
    let card = h
        .query_all_by(|n| n.role() == Role::Group && n.label().as_deref() == Some("granite-4.2-3b"))
        .next()
        .expect("the card");
    card.children_recursive()
        .find(|n| n.accesskit_node().role() == Role::Image)
        .and_then(|n| n.accesskit_node().value())
        .unwrap_or_default()
}

/// A scripted load (`AppEvent::Server`): the card shows the stage and the time left, the
/// memory bar fills as the stages pass, Activity lists it; once Ready nothing loads and
/// the page asks for no frame.
#[test]
fn a_loading_model_shows_its_stage_time_left_and_filling_bar_then_goes_idle() {
    let (fresh, running) = fixture();
    let plan = MemoryPlan {
        weights_mib: 1900,
        kv_mib: 600,
        compute_mib: 400,
        budget_mib: 4437,
        ctx: 32768,
        kv: "f16".into(),
    };
    let stopped = with_installed(&fresh, vec![planned("granite-4.2-3b", plan, Fit::Fits)]);
    let mut m = loaded(stopped, None);
    m.apply(AppAction::Done(Outcome::ModelRows(vec![local_row(
        "granite-4.2-3b",
        None,
    )])));
    let mut h = harness(Page::new(m));
    h.run();
    feed(&mut h, AppAction::Tick { now: 100.0 });
    let server = |h: &mut Harness<'_, Page>, state| {
        feed(
            h,
            AppAction::Host(low_types::AppEvent::Server {
                model: "granite-4.2-3b".into(),
                state,
            }),
        )
    };
    use low_types::LoadStage as S;
    server(&mut h, stage(S::Read, None, None));
    feed(&mut h, AppAction::Tick { now: 102.0 });
    assert_outline(&h, &["granite-4.2-3b", "Loading", "Cancel", "More actions"]);
    assert_eq!(load_words(&h).as_deref(), Some("reading the model · 2 s"));
    assert!(
        card_memory(&h).starts_with("0.0 of 4.3 gigabytes"),
        "{}",
        card_memory(&h)
    );
    // It reads its words again at most twice a second while it loads.
    assert!(repaint_delay(&h) <= Duration::from_millis(500));

    // Against the last recorded load: the time left, and the weights coming in.
    server(&mut h, stage(S::Weights, Some(0.6), Some(9000)));
    assert_eq!(load_words(&h).as_deref(), Some("about 9 s left"));
    assert!(
        card_memory(&h).contains("Weights 0.7"),
        "0.4 of the weights: {}",
        card_memory(&h)
    );
    server(&mut h, stage(S::Warm, Some(0.85), Some(1500)));
    assert!(
        card_memory(&h).starts_with("2.8 of 4.3 gigabytes"),
        "{}",
        card_memory(&h)
    );
    tab(&mut h, ModelsTab::Activity);
    assert_outline(&h, &["granite-4.2-3b", "Loading granite-4.2-3b", "Cancel"]);

    // Ready: it ran for 4 s; the overview says it runs.
    feed(&mut h, AppAction::Tick { now: 104.0 });
    server(
        &mut h,
        low_types::LocalState::Ready {
            port: 41231,
            ctx: 32768,
            owned: true,
        },
    );
    feed(
        &mut h,
        AppAction::Done(Outcome::Models {
            overview: Ok(Box::new(running)),
            default_model: None,
            models_dir: String::new(),
        }),
    );
    assert_outline(&h, &["granite-4.2-3b", "Loaded in 4 s"]);
    tab(&mut h, ModelsTab::Library);
    assert_eq!(load_words(&h), None, "nothing loads");
    assert_outline(&h, &["granite-4.2-3b", "Running", "Stop"]);
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(repaint_delay(&h), Duration::MAX, "no frame once Ready");
}

/// Discover's chips filter the rows, and a Hugging Face address in the search field offers
/// to look it up, then shows its files.
#[test]
fn discover_filters_and_looks_up_a_hugging_face_address() {
    let (fresh, _) = fixture();
    let mut h = harness(Page::new(loaded(fresh, None)));
    tab(&mut h, ModelsTab::Discover);
    assert_eq!(count(&h, Role::Button, "Qwen3.5 4B"), 1);
    click(&mut h, "Small");
    assert_eq!(h.state_mut().cache.get::<ModelsUi>().filters, ["small"]);
    assert_eq!(
        count(&h, Role::Button, "IBM Granite 4.2 3B"),
        1,
        "1.5 GB is small"
    );
    // Filters are and-ed: a small coding model, by its tags.
    click(&mut h, "Coding");
    let (fitting, too_big) = h.state().model.models.discover(&["small", "coding"], "");
    assert!(fitting.is_empty());
    assert_eq!(
        too_big.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["granite-4.2-8b"]
    );
    click(&mut h, "Vision");
    assert_outline(&h, &["No model matches", "Clear the filters"]);
    click(&mut h, "Clear the filters");
    assert!(h.state_mut().cache.get::<ModelsUi>().filters.is_empty());

    h.state_mut().cache.get::<ModelsUi>().query =
        "huggingface.co/ibm-granite/granite-4.2-8b-GGUF".into();
    h.run();
    click(&mut h, "Look up on Hugging Face");
    assert_eq!(
        h.state().effects,
        [Effect::ListFiles {
            key: low_view::app::LOOKUP.into(),
            spec: "ibm-granite/granite-4.2-8b-GGUF".into(),
        }]
    );
    assert_outline(&h, &["Reading the file list"]);
}

/// The detail panel's context control asks the host for a plan once it stops moving, and
/// redraws the bar and the verdict from the answer.
#[test]
fn the_context_control_asks_for_a_plan_after_its_pause() {
    let (_, running) = fixture();
    let mut page = Page::new(loaded(running, None));
    open_details(&mut page.cache, "granite-4.2-3b");
    // Frames a 60th of a second apart, so a pause of 150 ms is ten of them.
    let mut h = Harness::builder()
        .with_size(vec2(1180.0, 1400.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(|ui, p: &mut Page| p.show(ui), page);
    h.run();
    assert_outline(
        &h,
        &["Fits", "at 32K context · KV cache f16", "Context size"],
    );
    // Moved twice in quick succession: asked once, 150 ms after the last move.
    h.state_mut().actions.clear();
    h.get_by_label("8K").click();
    h.step();
    assert!(
        h.state()
            .actions
            .iter()
            .all(|a| !matches!(a, UiAction::PlanModel { .. }))
    );
    h.get_by_label("64K").click();
    h.run();
    let asked: Vec<UiAction> = h
        .state()
        .actions
        .iter()
        .filter(|a| matches!(a, UiAction::PlanModel { .. }))
        .cloned()
        .collect();
    assert_eq!(
        asked,
        [UiAction::PlanModel {
            model: "granite-4.2-3b".into(),
            ctx: Some(65536)
        }]
    );
    assert_outline(
        &h,
        &["Fits", "at 32K context · KV cache f16 · working it out"],
    );
    let plan = MemoryPlan {
        weights_mib: 1940,
        kv_mib: 2300,
        compute_mib: 433,
        budget_mib: 4437,
        ctx: 65536,
        kv: "f16".into(),
    };
    feed(
        &mut h,
        AppAction::Done(Outcome::ModelPlan {
            model: "granite-4.2-3b".into(),
            ctx: Some(65536),
            plan: Ok(plan),
        }),
    );
    assert_outline(&h, &["Too big", "at 64K context · KV cache f16"]);
}

// ---------------------------------------------------------------------------------------
// Captures of what the screen list does not show (the lane's comparison with the
// wireframes of plan-frontier 5.4). Ignored, since it needs a GPU and writes files:
// `LOW_SCREENS_DIR=<dir> cargo test -p low-app --no-default-features --test models -- --ignored`

fn shot(h: &mut Harness<'_, Page>, name: &str) {
    let dir = std::path::PathBuf::from(
        std::env::var("LOW_SCREENS_DIR").unwrap_or_else(|_| "target/screens".into()),
    );
    std::fs::create_dir_all(&dir).unwrap();
    for _ in 0..4 {
        h.run();
    }
    let image = h.render().unwrap_or_else(|e| panic!("{name}: {e}"));
    let path = dir.join(format!("egui-{name}.png"));
    image.save(&path).unwrap();
    println!("wrote {}", path.display());
}

#[test]
#[ignore = "draws the lane's captures: needs a GPU, writes PNGs"]
fn the_model_manager_states_are_drawn_to_png() {
    use low_view::fixtures::{self, Screen};
    let page = |m: AppModel| {
        Harness::builder()
            .with_size(vec2(1180.0, 960.0))
            .with_pixels_per_point(2.0)
            .with_max_steps(12)
            .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
            .build_ui_state(|ui, p: &mut Page| p.show(ui), Page::new(m))
    };
    let base = || fixtures::screen(Screen::Models).model;

    // The detail panel of the running model.
    let mut p = Page::new(base());
    open_details(&mut p.cache, fixtures::LOCAL);
    let mut h = Harness::builder()
        .with_size(vec2(1180.0, 960.0))
        .with_pixels_per_point(2.0)
        .with_max_steps(12)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(|ui, p: &mut Page| p.show(ui), p);
    shot(&mut h, "models-detail-panel");

    // granite loads at the weights against a recorded load; a download runs at a rate.
    let busy = || {
        let mut m = base();
        m.apply(AppAction::Tick { now: 50.0 });
        m.apply(AppAction::Host(low_types::AppEvent::Server {
            model: "granite-4.2-3b".into(),
            state: stage(low_types::LoadStage::Weights, Some(0.6), Some(9000)),
        }));
        let spec = pull(fixtures::DOWNLOAD, None);
        m.apply(AppAction::Ui(UiAction::Models(ModelsAction::Resume(
            spec.clone(),
        ))));
        m.apply(AppAction::Done(Outcome::JobStarted {
            id: JobId(9),
            purpose: JobPurpose::Pull(spec),
        }));
        for i in 0..40u64 {
            let rate = 12_000_000 + (i * 7919 % 13) * 400_000;
            m.apply(AppAction::Host(low_types::AppEvent::Job {
                id: JobId(9),
                event: JobEvent::Progress {
                    rate: Some(rate),
                    done: 2_254_857_830 + i * 20_000_000,
                    total: 3_650_722_201,
                    note: "granite-4.2-8b-Q4_K_M.gguf".into(),
                },
            }));
        }
        m
    };
    let mut h = page(busy());
    shot(&mut h, "models-library-loading");
    for (tab, name) in [
        (ModelsTab::Activity, "models-activity-live"),
        (ModelsTab::Discover, "models-discover-downloading"),
    ] {
        let mut m = busy();
        m.apply(AppAction::Ui(UiAction::Models(ModelsAction::Tab(tab))));
        let mut h = page(m);
        shot(&mut h, name);
    }
}

// ---------------------------------------------------------------------------------------
// "Add a model from Hugging Face" (`low_view::app::hf`)

/// A long Hugging Face link, as a user pastes it.
const LONG_HF_LINK: &str = "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/blob/main/Qwen3VL-4B-Instruct-Q4_K_M.gguf";

use low_app::ui::a11y::hf as hf_names;
use low_app::ui::pages::models::hf::{EMPTY, HfDialog};
use low_view::app::LOOKUP;
use low_view::words;

fn hf_open(h: &mut Harness<'_, Page>) -> Option<HfDialog> {
    h.state_mut().cache.get::<ModelsUi>().hf.clone()
}

/// The dialog's text, set as a paste would.
fn hf_type(h: &mut Harness<'_, Page>, text: &str) {
    h.state_mut()
        .cache
        .get::<ModelsUi>()
        .hf
        .as_mut()
        .unwrap()
        .text = text.into();
    h.run();
}

/// Whether the button named `name` can be used.
fn enabled(h: &Harness<'_, Page>, name: &str) -> bool {
    let n = h.get_by_label(name);
    !n.accesskit_node().is_disabled()
}

/// Two GGUF files of the Qwen repository, the first recommended.
fn qwen_files() -> low_types::overview::RepoFiles {
    low_types::overview::RepoFiles {
        repo: "Qwen/Qwen3-VL-4B-Instruct-GGUF".into(),
        files: vec![
            low_types::overview::RepoFile {
                label: "Qwen3VL-4B-Instruct-Q4_K_M.gguf".into(),
                size: 2_500_000_000,
                fit: Fit::Fits,
                ctx: Some(32768),
                kv: None,
            },
            low_types::overview::RepoFile {
                label: "Qwen3VL-4B-Instruct-Q8_0.gguf".into(),
                size: 4_300_000_000,
                fit: Fit::NoFit,
                ctx: None,
                kv: None,
            },
        ],
        recommended: Some(0),
        target_ctx: Some(32768),
    }
}

/// Discover's "Add from Hugging Face…" opens the dialog: what it is for, the field (with
/// the focus), where to find an address, an example, GGUF only, how to paste. Esc closes
/// it, whatever is typed.
#[test]
fn the_hugging_face_dialog_opens_from_discover_and_says_what_it_is_for() {
    let (fresh, _) = fixture();
    let mut h = harness(Page::new(loaded(fresh, None)));
    tab(&mut h, ModelsTab::Discover);
    assert_outline(&h, &[hf_names::ADD_FROM_HF, words::ADD_GGUF]);
    click(&mut h, hf_names::ADD_FROM_HF);
    assert_eq!(
        hf_open(&mut h),
        Some(HfDialog {
            text: String::new(),
            from_library: false
        })
    );
    let paste = words::fill(
        words::HF_PASTE,
        &[("keys", low_app::ui::pages::models::hf::paste_keys())],
    );
    assert_outline(
        &h,
        &[
            words::HF_WHAT,
            words::HF_WHERE,
            words::HF_FOR_EXAMPLE,
            words::HF_EXAMPLE_LINK,
            words::HF_EXAMPLE_NAME,
            words::HF_GGUF_ONLY,
            &paste,
            // Drawn right to left: the main action first.
            hf_names::LOOK_UP,
            words::CANCEL,
        ],
    );
    assert!(
        h.get_by_label(hf_names::FIELD).is_focused(),
        "the field has the focus"
    );
    // Only from the Library: "Add a .gguf file…" is Discover's own button here.
    assert_eq!(count(&h, Role::Button, words::ADD_GGUF), 1);
    // A paste lands in the field.
    h.event(egui::Event::Paste("qwen 4b".into()));
    h.run();
    assert_eq!(hf_open(&mut h).unwrap().text, "qwen 4b");
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(hf_open(&mut h), None, "Esc cancels at once");
    assert!(h.state().effects.is_empty());
    assert_eq!(count(&h, Role::Button, hf_names::LOOK_UP), 0);
}

/// The Library's "Add a model" tile opens the dialog, with "Add a .gguf file…" among its
/// actions; that asks for the file and closes it.
#[test]
fn the_library_tile_opens_the_hugging_face_dialog() {
    let (_, running) = fixture();
    let mut h = harness(Page::new(loaded(running, None)));
    click(&mut h, names_add_a_model());
    assert_eq!(h.state().model.models.tab, ModelsTab::Library, "it stays");
    assert_eq!(hf_open(&mut h).map(|d| d.from_library), Some(true));
    assert_outline(&h, &[hf_names::LOOK_UP, words::ADD_GGUF, words::CANCEL]);
    click(&mut h, words::ADD_GGUF);
    assert_eq!(h.state().effects, [Effect::PickModelFile]);
    assert_eq!(hf_open(&mut h), None);
}

fn names_add_a_model() -> &'static str {
    low_app::ui::a11y::names::ADD_A_MODEL
}

/// The line under the field follows what is typed and the lookup; "Look up" is usable
/// only for an address not being looked up; Enter looks up the address's spec; a failure
/// is said in the dialog's words; the files found are its table, and "Download <size>"
/// downloads the picked one and closes the dialog.
#[test]
fn the_hugging_face_dialog_checks_looks_up_and_downloads() {
    let (fresh, _) = fixture();
    let mut h = harness(Page::new(loaded(fresh, None)));
    tab(&mut h, ModelsTab::Discover);
    click(&mut h, hf_names::ADD_FROM_HF);
    // Empty: no line, "Look up" waits, and Enter does not close the dialog.
    assert!(!enabled(&h, hf_names::LOOK_UP));
    assert!(!outline(&h).iter().any(|l| l == EMPTY));
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        hf_open(&mut h).is_some(),
        "Enter with nothing to look up keeps it open"
    );
    assert!(h.state().effects.is_empty());
    // Not an address.
    hf_type(&mut h, "qwen 4b");
    assert_outline(&h, &[words::HF_NOT_ADDRESS]);
    assert!(!enabled(&h, hf_names::LOOK_UP));
    // An address: the repository and the file it names.
    hf_type(&mut h, LONG_HF_LINK);
    assert_outline(
        &h,
        &["✓ Qwen/Qwen3-VL-4B-Instruct-GGUF · Qwen3VL-4B-Instruct-Q4_K_M.gguf"],
    );
    assert!(enabled(&h, hf_names::LOOK_UP));
    // Enter looks up the spec, not the link.
    h.get_by_label(hf_names::FIELD).focus();
    h.run();
    h.state_mut().effects.clear();
    h.key_press(egui::Key::Enter);
    h.run();
    let spec = "Qwen/Qwen3-VL-4B-Instruct-GGUF/blob/main/Qwen3VL-4B-Instruct-Q4_K_M.gguf";
    assert_eq!(
        h.state().effects,
        [Effect::ListFiles {
            key: LOOKUP.into(),
            spec: spec.into(),
        }]
    );
    assert!(hf_open(&mut h).is_some());
    assert_outline(&h, &[words::HF_LOOKING]);
    assert!(!enabled(&h, hf_names::LOOK_UP), "not twice");
    // It failed: why, in the dialog's words; it can be looked up again.
    feed(
        &mut h,
        AppAction::Done(Outcome::Files {
            key: LOOKUP.into(),
            result: Err("cannot reach https://huggingface.co: error sending request".into()),
        }),
    );
    assert_outline(&h, &[words::HF_UNREACHABLE]);
    assert!(enabled(&h, hf_names::LOOK_UP));
    // Found: the files, the recommended one picked, and its download as the main action.
    click(&mut h, hf_names::LOOK_UP);
    feed(
        &mut h,
        AppAction::Done(Outcome::Files {
            key: LOOKUP.into(),
            result: Ok(qwen_files()),
        }),
    );
    assert_outline(
        &h,
        &[
            "✓ Qwen/Qwen3-VL-4B-Instruct-GGUF · Qwen3VL-4B-Instruct-Q4_K_M.gguf · 2 GGUF files",
            words::HF_PICK,
            "Qwen3VL-4B-Instruct-Q4_K_M.gguf",
            "Recommended",
            "Qwen3VL-4B-Instruct-Q8_0.gguf",
            "Download 2.5 GB",
            words::CANCEL,
        ],
    );
    assert!(
        !outline(&h).iter().any(|l| l == words::HF_WHERE),
        "the help gives way to the table"
    );
    // One download button: the dialog's, not the table's too.
    assert_eq!(count(&h, Role::Button, "Download 2.5 GB"), 1);
    click(&mut h, "Qwen3VL-4B-Instruct-Q8_0.gguf");
    click(&mut h, "Download 4.3 GB");
    let job = pull(spec, Some("Qwen3VL-4B-Instruct-Q8_0.gguf"));
    assert_eq!(
        h.state().effects,
        [Effect::StartJob {
            spec: job.clone(),
            purpose: JobPurpose::Pull(job)
        }]
    );
    assert_eq!(hf_open(&mut h), None, "the download closes it");
}

/// The long link fits: the field is inside the dialog, the dialog inside a small window,
/// and Discover's card for a pasted link keeps its button inside the card.
#[test]
fn a_long_link_fits_the_field_the_dialog_and_the_card() {
    let (fresh, _) = fixture();
    for (w, ht) in [(1180.0, 900.0), (560.0, 520.0)] {
        let mut m = loaded(fresh.clone(), None);
        m.apply(AppAction::Ui(UiAction::Models(ModelsAction::Tab(
            ModelsTab::Discover,
        ))));
        let mut p = Page::new(m);
        p.cache.get::<ModelsUi>().query = LONG_HF_LINK.into();
        let mut h = Harness::builder()
            .with_size(vec2(w, ht))
            .with_max_steps(12)
            .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
            .build_ui_state(|ui, p: &mut Page| p.show(ui), p);
        h.run();
        // The card: the address cut short before the button, the button in the column
        // (whose right edge is that of "Add a .gguf file…").
        let spec = low_view::app::ModelsState::hf_address(LONG_HF_LINK).unwrap();
        let address = h
            .query_all_by(|n| n.role() == Role::Label && n.value().as_deref() == Some(&spec))
            .next()
            .expect("the address in the card")
            .rect();
        let button = h.get_by_label(low_app::ui::a11y::names::LOOK_UP_HF).rect();
        let column = h.get_by_label(words::ADD_GGUF).rect().right();
        assert!(
            address.right() <= button.left() + 0.5,
            "{w}: the address {address:?} runs under the button {button:?}"
        );
        assert!(
            button.right() <= column + 0.5,
            "{w}: the card's button {button:?} goes past the column ({column})"
        );
        // The dialog with the link in it.
        click(&mut h, hf_names::ADD_FROM_HF);
        hf_type(&mut h, LONG_HF_LINK);
        let dialog =
            low_app::ui::widgets::Dialog::rect(&h.ctx, low_app::ui::pages::models::hf::DIALOG)
                .expect("the dialog");
        let field = h.get_by_label(hf_names::FIELD).rect();
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(w, ht));
        assert!(
            window.contains_rect(dialog),
            "{w}: the dialog {dialog:?} is outside the window"
        );
        assert!(
            dialog.left() >= 24.0 - 0.5 && dialog.right() <= w - 24.0 + 0.5,
            "{w}: the dialog {dialog:?} keeps 24 from the sides"
        );
        assert!(
            dialog.contains_rect(field),
            "{w}: the field {field:?} is outside the dialog {dialog:?}"
        );
        assert!(
            field.width() > dialog.width() - 64.0,
            "{w}: the field is full width"
        );
    }
}

/// Discover with the long link, and the dialog: with it, with words that are not an
/// address, and with the files found. `LOW_SHOT_PREFIX` names them (before / after).
#[test]
#[ignore = "draws the Hugging Face input's captures: needs a GPU, writes PNGs"]
fn the_hugging_face_input_is_drawn_to_png() {
    let prefix = std::env::var("LOW_SHOT_PREFIX").unwrap_or_else(|_| "after".into());
    let (fresh, _) = fixture();
    let build = |w: f32, ht: f32, p: Page| {
        Harness::builder()
            .with_size(vec2(w, ht))
            .with_pixels_per_point(2.0)
            .with_max_steps(12)
            .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
            .build_ui_state(|ui, p: &mut Page| p.show(ui), p)
    };
    let discover = || {
        let mut m = loaded(fresh.clone(), None);
        m.apply(AppAction::Ui(UiAction::Models(ModelsAction::Tab(
            ModelsTab::Discover,
        ))));
        m
    };
    for (w, ht) in [(1180.0, 760.0), (640.0, 640.0)] {
        let mut p = Page::new(discover());
        p.cache.get::<ModelsUi>().query = LONG_HF_LINK.into();
        let mut h = build(w, ht, p);
        shot(&mut h, &format!("{prefix}-discover-long-link-{w}"));
    }
    if prefix == "before" {
        return;
    }
    let dialog = |text: &str, from_library: bool| {
        let mut p = Page::new(discover());
        p.cache.get::<ModelsUi>().hf = Some(HfDialog {
            text: text.into(),
            from_library,
        });
        p
    };
    for (w, ht) in [(1180.0, 760.0), (640.0, 640.0)] {
        let mut h = build(w, ht, dialog("", true));
        shot(&mut h, &format!("{prefix}-dialog-empty-{w}"));
        let mut h = build(w, ht, dialog(LONG_HF_LINK, false));
        shot(&mut h, &format!("{prefix}-dialog-long-link-{w}"));
    }
    let mut h = build(1180.0, 760.0, dialog("qwen 4b", false));
    shot(&mut h, &format!("{prefix}-dialog-invalid"));
    let mut h = build(1180.0, 760.0, dialog(LONG_HF_LINK, false));
    let spec = low_view::app::ModelsState::hf_address(LONG_HF_LINK).unwrap();
    h.state_mut()
        .model
        .apply(AppAction::Ui(UiAction::Models(ModelsAction::LookUp(spec))));
    shot(&mut h, &format!("{prefix}-dialog-looking"));
    h.state_mut().model.apply(AppAction::Done(Outcome::Files {
        key: LOOKUP.into(),
        result: Ok(qwen_files()),
    }));
    shot(&mut h, &format!("{prefix}-dialog-files"));
    let mut h = build(1180.0, 760.0, dialog("owner/no-such-model", false));
    h.state_mut()
        .model
        .apply(AppAction::Ui(UiAction::Models(ModelsAction::LookUp(
            "owner/no-such-model".into(),
        ))));
    h.state_mut().model.apply(AppAction::Done(Outcome::Files {
        key: LOOKUP.into(),
        result: Err("no model repo `owner/no-such-model` with revision `main`".into()),
    }));
    shot(&mut h, &format!("{prefix}-dialog-failed"));
}
