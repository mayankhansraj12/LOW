//! The Usage screen (ui-spec.md 6.13) and the words of cost in the status line and the
//! inspector (5.18, 6.1.5), driven headless through the reducer and the accessibility
//! tree, from `tests/fixtures/ui/usage-summary.json`. Run with
//! `cargo test -p low-app --no-default-features --test usage`; with `LOW_OUTLINE=print` the
//! page's egui outline is printed.

use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::ui::UiCache;
use low_app::ui::inspector::model::ModelFacts;
use low_app::ui::pages::usage::{self, usage_page};
use low_app::ui::session::status_line;
use low_app::ui::theme::{self, Look};
use low_app::ui::widgets::bars;
use low_types::{
    Billing, ExportFormat, ExportWhat, JobEvent, JobId, PriceList, Rate, SessionId, SessionStats,
    UsagePage, UsageSummary,
};
use low_view::AppState;
use low_view::app::usage::{UsageAction, UsageEffect, UsageOutcome};
use low_view::app::{AppAction, AppModel, Effect, Outcome, Route, UiAction};
use low_view::fixtures::{self, Screen};
use low_view::outline::{self, Platform};
use std::time::Duration;

// ---------------------------------------------------------------------------------------
// Fixtures

fn doc() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/ui/usage-summary.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn summary(key: &str) -> Box<UsageSummary> {
    Box::new(serde_json::from_value(doc()[key].clone()).unwrap())
}

fn records(key: &str) -> Box<UsagePage> {
    Box::new(serde_json::from_value(doc()[key].clone()).unwrap())
}

fn open() -> AppAction {
    AppAction::Ui(UiAction::Usage(UsageAction::Open {
        range: None,
        session: None,
    }))
}

fn answer(o: UsageOutcome) -> AppAction {
    AppAction::Done(Outcome::Usage(o))
}

/// The page open on the week by model.
fn shown(m: &mut AppModel) {
    m.apply(open());
    m.apply(answer(UsageOutcome::Summary(Ok(summary("by_model")))));
}

// ---------------------------------------------------------------------------------------
// The outline (outline-usage.txt)

/// What the outline lists of a node: the canonical roles of `low_view::outline`, mapped as
/// `outline.rs` maps them; plain text only when it has a name of its own (the totals' cells
/// and class lines), not the words of a label.
fn role_of<'t>(n: &impl NodeT<'t>) -> Option<&'static str> {
    let a = n.accesskit_node();
    Some(match a.role() {
        Role::Button | Role::Link | Role::MenuItem => {
            if a.has_popup().is_some() {
                "menu-button"
            } else if a.toggled().is_some() {
                "toggle"
            } else {
                "button"
            }
        }
        Role::Switch => "toggle",
        Role::CheckBox => "checkbox",
        Role::RadioGroup => "radio-group",
        Role::RadioButton | Role::MenuItemRadio => "radio",
        Role::TextInput | Role::SearchInput | Role::MultilineTextInput => "text-field",
        Role::List | Role::ListBox | Role::Log | Role::Tree => "list",
        Role::Row | Role::TreeItem => "row",
        Role::ListItem | Role::ListBoxOption => "item",
        Role::Heading => "heading",
        Role::Label => "text",
        Role::Splitter => "splitter",
        Role::Group => "group",
        Role::Dialog | Role::AlertDialog => "dialog",
        Role::Image => "image",
        Role::ProgressIndicator => "progress",
        Role::Status => "status",
        _ => return None,
    })
}

fn walk<'t, N: NodeT<'t> + 't>(n: &N, depth: usize, out: &mut Vec<String>) {
    let a = n.accesskit_node();
    if a.is_hidden() {
        return;
    }
    let label = a.label().unwrap_or_default();
    let listed = role_of(n).and_then(|role| {
        let name = if role == "text" {
            label.clone()
        } else if label.trim().is_empty() {
            String::new()
        } else {
            label.clone()
        };
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        (!name.is_empty()).then_some((role, name))
    });
    let below = match listed {
        Some((role, name)) => {
            out.push(format!("{}{role} {name}", "  ".repeat(depth)));
            let nests = matches!(role, "list" | "radio-group" | "group" | "dialog");
            if !nests {
                return;
            }
            depth + 1
        }
        None => depth,
    };
    for c in n.children() {
        walk(&c, below, out);
    }
}

/// The fixture's egui lines, read by `low_view::outline`.
fn fixture_outline() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/ui/outline-usage.txt"
    );
    let lines = outline::parse(&std::fs::read_to_string(path).unwrap())
        .unwrap_or_else(|e| panic!("outline-usage.txt: {e}"));
    outline::for_platform(&lines, Platform::Egui)
}

struct Screen_ {
    model: AppModel,
    cache: UiCache,
}

#[test]
fn the_page_draws_outline_usage_txt() {
    // Under construction (`outline-paused.txt`): compared only with LOW_OUTLINE_ALL=1.
    if outline::paused("usage") {
        eprintln!("outline-usage.txt is paused; LOW_OUTLINE_ALL=1 checks it");
        return;
    }
    let mut st = fixtures::screen(Screen::Models);
    shown(&mut st.model);
    assert_eq!(st.model.route, Route::Usage);
    let app = Screen_ {
        model: st.model,
        cache: UiCache::default(),
    };
    let (w, h) = Screen::Models.size();
    let mut h = Harness::builder()
        .with_size(vec2(w, h))
        .with_max_steps(20)
        .build_ui_state(
            |ui, s: &mut Screen_| {
                let _ = low_app::ui::frame(ui, &s.model, &mut s.cache, None);
                low_app::ui::end_frame(ui.ctx());
            },
            app,
        );
    h.run_ok();
    let mut lines = Vec::new();
    walk(&h.root(), 0, &mut lines);
    let got = lines.join("\n");
    if std::env::var("LOW_OUTLINE").as_deref() == Ok("print") {
        eprintln!("--- usage (egui)\n{got}\n");
    }
    let want = fixture_outline();
    if want != got {
        let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
        let i = w.iter().zip(&g).take_while(|(a, b)| a == b).count();
        panic!(
            "the egui outline differs from outline-usage.txt at line {}: expected {:?}, the app has {:?}\n--- the app's\n{got}",
            i + 1,
            w.get(i).copied().unwrap_or("(the end)"),
            g.get(i).copied().unwrap_or("(the end)")
        );
    }
}

/// The page in the whole window: what the frame asks is reduced, as the shell does.
struct Window {
    model: AppModel,
    cache: UiCache,
    actions: Vec<UiAction>,
}

fn window() -> Harness<'static, Window> {
    let mut st = fixtures::screen(Screen::Models);
    shown(&mut st.model);
    let (w, h) = Screen::Models.size();
    let mut h = Harness::builder()
        .with_size(vec2(w, h))
        .with_max_steps(20)
        .build_ui_state(
            |ui, s: &mut Window| {
                let out = low_app::ui::frame(ui, &s.model, &mut s.cache, None);
                low_app::ui::end_frame(ui.ctx());
                for a in &out {
                    s.model.apply(AppAction::Ui(a.clone()));
                }
                s.actions.extend(out);
            },
            Window {
                model: st.model,
                cache: UiCache::default(),
                actions: Vec::new(),
            },
        );
    h.run();
    h
}

/// Esc after a narrowing goes back to the range it replaced; another Esc leaves the page.
#[test]
fn esc_undoes_a_narrowing_before_it_leaves_the_page() {
    let mut h = window();
    h.state_mut()
        .model
        .apply(AppAction::Ui(UiAction::Usage(UsageAction::Bar(2))));
    h.state_mut()
        .model
        .apply(answer(UsageOutcome::Summary(Ok(summary("by_model")))));
    h.run();
    assert!(h.state().model.usage.undo.is_some());
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().model.route, Route::Usage);
    assert!(h.state().model.usage.undo.is_none());
    assert_eq!(
        h.state().model.usage.range(),
        Some(low_types::UsageRange::Week)
    );
    h.state_mut()
        .model
        .apply(answer(UsageOutcome::Summary(Ok(summary("by_model")))));
    h.run();
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().model.route, Route::Workspace);
}

/// A session clicked in the sidebar while the page is open goes back to its chat.
#[test]
fn a_session_in_the_sidebar_goes_back_to_the_chat() {
    // The open session's row, and another's.
    for row in ["Fix flaky parser test", "Add retry to the fetch client"] {
        let mut h = window();
        assert_eq!(h.state().model.route, Route::Usage);
        h.query_all_by(|n| n.role() == Role::Row && n.label().as_deref() == Some(row))
            .next()
            .expect("the sidebar's row")
            .click();
        h.run();
        let acts = &h.state().actions;
        assert!(
            acts.iter()
                .any(|a| matches!(a, UiAction::SelectSession { .. })),
            "{row}: {acts:?}"
        );
        assert_eq!(h.state().model.route, Route::Workspace, "{row}");
    }
}

// ---------------------------------------------------------------------------------------
// The page alone

struct Page {
    model: AppModel,
    cache: UiCache,
    /// The actions of every frame, already reduced.
    actions: Vec<UiAction>,
    /// The effects they asked for, in order.
    effects: Vec<Effect>,
}

impl Page {
    fn new(model: AppModel) -> Self {
        Self {
            model,
            cache: UiCache::default(),
            actions: Vec::new(),
            effects: Vec::new(),
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        let mut out = Vec::new();
        usage_page(ui, &self.model, &mut self.cache, &mut out);
        for a in &out {
            self.effects
                .extend(self.model.apply(AppAction::Ui(a.clone())));
        }
        self.actions.extend(out);
    }
}

fn harness(model: AppModel) -> Harness<'static, Page> {
    let mut h = Harness::builder()
        .with_size(vec2(1180.0, 1700.0))
        .with_max_steps(12)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(|ui, p: &mut Page| p.show(ui), Page::new(model));
    h.run();
    h
}

fn page() -> Harness<'static, Page> {
    let mut m = AppModel::new(true);
    shown(&mut m);
    harness(m)
}

fn feed(h: &mut Harness<'_, Page>, a: AppAction) -> Vec<Effect> {
    let fx = h.state_mut().model.apply(a);
    h.run();
    fx
}

fn clear(h: &mut Harness<'_, Page>) {
    h.state_mut().actions.clear();
    h.state_mut().effects.clear();
}

fn click(h: &mut Harness<'_, Page>, role: Role, name: &str) {
    clear(h);
    let name_ = name.to_string();
    h.query_all_by(move |n| n.role() == role && n.label().as_deref() == Some(name_.as_str()))
        .next()
        .unwrap_or_else(|| panic!("no {role:?} `{name}` to click"))
        .click();
    h.run();
}

fn has(h: &Harness<'_, Page>, role: Role, name: &str) -> bool {
    let name = name.to_string();
    h.query_all_by(move |n| n.role() == role && n.label().as_deref() == Some(name.as_str()))
        .next()
        .is_some()
}

/// Some node says `text`, as its name or its value.
fn has_value(h: &Harness<'_, Page>, text: &str) -> bool {
    let t = text.to_string();
    h.query_all_by(move |n| {
        n.label().as_deref() == Some(t.as_str()) || n.value().as_deref() == Some(t.as_str())
    })
    .next()
    .is_some()
}

fn usage_actions(h: &Harness<'_, Page>) -> Vec<UsageAction> {
    h.state()
        .actions
        .iter()
        .filter_map(|a| match a {
            UiAction::Usage(u) => Some(u.clone()),
            _ => None,
        })
        .collect()
}

fn idle(h: &mut Harness<'_, Page>, what: &str) {
    h.run();
    let delay = h
        .output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX);
    assert_eq!(delay, Duration::MAX, "{what} asks for no more frames");
}

#[test]
fn the_page_goes_idle_in_every_state() {
    let mut h = page();
    idle(&mut h, "the week by model");
    feed(
        &mut h,
        AppAction::Ui(UiAction::Usage(UsageAction::Metric(
            low_view::usage::ChartMetric::Tokens,
        ))),
    );
    idle(&mut h, "the tokens chart");
    feed(
        &mut h,
        AppAction::Ui(UiAction::Usage(UsageAction::Reprice(true))),
    );
    feed(
        &mut h,
        answer(UsageOutcome::Summary(Ok(summary("by_day_reprice")))),
    );
    idle(&mut h, "current prices by day");
    // The drill-down.
    feed(
        &mut h,
        AppAction::Ui(UiAction::Usage(UsageAction::Open {
            range: None,
            session: Some(SessionId("20261129-0915-k3f9aq".into())),
        })),
    );
    feed(
        &mut h,
        answer(UsageOutcome::Summary(Ok(summary("by_model")))),
    );
    feed(
        &mut h,
        answer(UsageOutcome::Records(Ok(records("records")))),
    );
    idle(&mut h, "a session's drill-down");
    // The Prices dialog.
    feed(&mut h, AppAction::Ui(UiAction::Usage(UsageAction::Back)));
    feed(
        &mut h,
        AppAction::Ui(UiAction::Usage(UsageAction::Prices(true))),
    );
    let list: PriceList = serde_json::from_value(doc()["prices"].clone()).unwrap();
    feed(&mut h, answer(UsageOutcome::Prices(Ok(Box::new(list)))));
    idle(&mut h, "the Prices dialog");
}

#[test]
fn the_import_banner_shows_its_progress_and_goes_idle() {
    let mut m = AppModel::new(true);
    m.apply(open());
    let mut s = summary("by_model");
    s.imported = false;
    let fx = m.apply(answer(UsageOutcome::Summary(Ok(s))));
    assert_eq!(fx, [Effect::Usage(UsageEffect::Import)]);
    m.apply(answer(UsageOutcome::Importing(JobId(4))));
    let p = JobEvent::Progress {
        rate: None,
        done: 136,
        total: 212,
        note: "136 of 212 sessions".into(),
    };
    assert!(low_view::app::usage::job_event(&mut m, JobId(4), &p).is_some());
    let mut h = harness(m);
    assert!(has_value(
        &h,
        "Reading 212 older sessions · 64 %. Totals grow until it ends."
    ));
    assert!(has(&h, Role::ProgressIndicator, "Reading older sessions"));
    idle(&mut h, "the import banner");
    click(&mut h, Role::Button, "Cancel");
    assert_eq!(h.state().effects, [Effect::CancelJob(JobId(4))]);
    assert!(!has(&h, Role::ProgressIndicator, "Reading older sessions"));
}

#[test]
fn empty_failed_and_loading_say_so() {
    // Empty.
    let mut m = AppModel::new(true);
    m.apply(open());
    let mut s = summary("by_model");
    s.total = Default::default();
    s.rows.clear();
    s.series.clear();
    s.billing.clear();
    m.apply(answer(UsageOutcome::Summary(Ok(s))));
    let mut h = harness(m);
    assert!(h.query_by_label(usage::EMPTY).is_some() || has_value(&h, usage::EMPTY));
    idle(&mut h, "the empty state");
    // Failed: "Try again" asks again.
    let mut m = AppModel::new(true);
    m.apply(open());
    m.apply(answer(UsageOutcome::Summary(Err("disk".into()))));
    let mut h = harness(m);
    assert!(has_value(&h, low_view::usage::FAILED));
    click(&mut h, Role::Button, usage::TRY_AGAIN);
    assert_eq!(usage_actions(&h), [UsageAction::Refresh]);
    assert!(matches!(
        &h.state().effects[..],
        [Effect::Usage(UsageEffect::Summary(_))]
    ));
    // Loading in low-memory mode says the word, and asks for no frames.
    let mut m = AppModel::new(true);
    m.apply(open());
    let mut h = Harness::builder()
        .with_size(vec2(1180.0, 900.0))
        .with_max_steps(12)
        .with_context_setup(|ctx| {
            theme::apply(
                ctx,
                Look::new(&low_view::theme::low_dark()).with_low_memory(true),
            )
        })
        .build_ui_state(|ui, p: &mut Page| p.show(ui), Page::new(m));
    h.run();
    assert!(has_value(&h, "Loading"));
    idle(&mut h, "loading in low-memory mode");
}

#[test]
fn the_chart_is_worked_out_once_for_its_data_width_and_metric() {
    let before = bars::geometry_builds();
    let mut h = page();
    let built = bars::geometry_builds() - before;
    assert!(built >= 1);
    // Frames with nothing new reuse it.
    for _ in 0..5 {
        h.run();
    }
    h.get_by_label("Prices\u{2026}").hover();
    h.run();
    assert_eq!(bars::geometry_builds() - before, built, "no new geometry");
    // A new metric is new geometry; a new answer too.
    feed(
        &mut h,
        AppAction::Ui(UiAction::Usage(UsageAction::Metric(
            low_view::usage::ChartMetric::Tokens,
        ))),
    );
    let after_metric = bars::geometry_builds() - before;
    assert!(after_metric > built);
    feed(&mut h, AppAction::Ui(UiAction::Usage(UsageAction::Refresh)));
    feed(
        &mut h,
        answer(UsageOutcome::Summary(Ok(summary("by_model")))),
    );
    assert!(bars::geometry_builds() - before > after_metric);
}

#[test]
fn the_chart_is_one_focus_stop_that_narrows_the_range() {
    let mut h = page();
    let name = "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25 Nov";
    assert!(has(&h, Role::Image, name));
    // A click narrows to the bar under the pointer.
    click(&mut h, Role::Image, name);
    let acts = usage_actions(&h);
    assert!(matches!(acts[..], [UsageAction::Bar(_)]), "{acts:?}");
    // Keys: focus it, Left moves, Enter narrows to the bar it is on.
    feed(
        &mut h,
        answer(UsageOutcome::Summary(Ok(summary("by_model")))),
    );
    clear(&mut h);
    h.get_by_label(name).focus();
    h.run();
    h.key_press(Key::ArrowLeft);
    h.run();
    h.key_press(Key::ArrowLeft);
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(usage_actions(&h), [UsageAction::Bar(4)]);
    let asked: Vec<_> = h
        .state()
        .effects
        .iter()
        .filter_map(|e| match e {
            Effect::Usage(UsageEffect::Summary(q)) => Some(q.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(asked[0].from.as_deref(), Some("2026-11-27"));
}

#[test]
fn a_row_click_sets_its_filter() {
    let mut h = page();
    assert!(has(&h, Role::List, usage::TABLE));
    for row in ["claude-opus-5-5", "gpt-6.2-sol", "bonsai-2.5-27b", "gpt-x"] {
        assert!(has(&h, Role::Row, row), "{row}");
    }
    click(&mut h, Role::Row, "gpt-x");
    assert_eq!(usage_actions(&h), [UsageAction::Row("openai/gpt-x".into())]);
    match &h.state().effects[..] {
        [Effect::Usage(UsageEffect::Summary(q))] => {
            assert_eq!(q.model.as_deref(), Some("openai/gpt-x"))
        }
        fx => panic!("{fx:?}"),
    }
    // A header click sorts.
    feed(
        &mut h,
        answer(UsageOutcome::Summary(Ok(summary("by_model")))),
    );
    click(&mut h, Role::ColumnHeader, "Requests");
    assert_eq!(
        usage_actions(&h),
        [UsageAction::Sort(low_view::app::usage::Column::Requests)]
    );
    // The cells say who paid.
    let v = |name: &str| {
        let name = name.to_string();
        h.query_all_by(move |n| n.role() == Role::Row && n.label().as_deref() == Some(&name))
            .next()
            .and_then(|n| n.accesskit_node().value())
            .unwrap_or_default()
    };
    assert!(
        v("gpt-6.2-sol").ends_with("Cost Plan · ~$0.548"),
        "{}",
        v("gpt-6.2-sol")
    );
    assert!(v("bonsai-2.5-27b").ends_with("Cost Local"));
    assert!(v("gpt-x").ends_with("Cost no price"));
}

fn value_of(h: &Harness<'_, Page>, role: Role, name: &str) -> Option<String> {
    let name = name.to_string();
    h.query_all_by(move |n| n.role() == role && n.label().as_deref() == Some(&name))
        .next()
        .and_then(|n| n.accesskit_node().value())
}

#[test]
fn the_tiles_read_their_value_and_note_and_set_the_chart() {
    let mut h = page();
    let cost = low_view::format::money(2.445);
    assert_eq!(
        value_of(&h, Role::Button, "Spend"),
        Some(format!("{cost}, ChatGPT plan: about $0.548 at API prices"))
    );
    assert_eq!(
        value_of(&h, Role::Button, "Tokens").as_deref(),
        Some("6.1M, 5.9M input · 185K output")
    );
    assert_eq!(
        value_of(&h, Role::Button, "Cache").as_deref(),
        Some("62 percent cached, saved $13.95, writes 61K")
    );
    assert_eq!(
        value_of(&h, Role::Button, "Speed").as_deref(),
        Some("27 tok/s, 1.4 s to first token")
    );
    assert_eq!(
        value_of(&h, Role::Button, "Work").as_deref(),
        Some("412 requests, 1 h 27 min · 3 retried")
    );
    assert_eq!(
        value_of(&h, Role::Label, "Local").as_deref(),
        Some("1.9M input, 88K output")
    );
    assert_eq!(
        value_of(&h, Role::Label, "12 requests have no price").as_deref(),
        Some("124K tokens")
    );
    // A tile sets the chart's metric; the chart's name follows.
    click(&mut h, Role::Button, "Cache");
    assert_eq!(
        usage_actions(&h),
        [UsageAction::Metric(low_view::usage::ChartMetric::Cache)]
    );
    assert!(
        h.query_all_by(|n| n.role() == Role::Image
            && n.label()
                .is_some_and(|l| l.starts_with("Cache per day, 23 to 29 Nov")))
            .next()
            .is_some()
    );
    click(&mut h, Role::Button, "Work");
    assert_eq!(
        usage_actions(&h),
        [UsageAction::Metric(low_view::usage::ChartMetric::Requests)]
    );
    // Speed has no metric: a click lists the speeds by who pays and leaves the chart be.
    click(&mut h, Role::Button, "Speed");
    assert!(usage_actions(&h).is_empty());
    assert!(has_value(&h, low_view::usage::SPEED_TITLE));
    for line in low_view::usage::speed_lines(&summary("by_model")) {
        assert!(has_value(&h, &line), "{line}");
    }
    assert!(has_value(&h, "Metered · 39 tok/s · 1.4 s to first token"));
    idle(&mut h, "the speed popover");
}

#[test]
fn stacking_draws_a_legend_that_filters() {
    let mut h = page();
    assert!(!has(&h, Role::List, "Legend"), "not stacked, no legend");
    click(&mut h, Role::RadioButton, "Model");
    let acts = usage_actions(&h);
    assert_eq!(acts, [UsageAction::Stack(Some(low_types::SeriesBy::Model))]);
    feed(
        &mut h,
        answer(UsageOutcome::Summary(Ok(summary("by_model_stacked")))),
    );
    assert!(has(&h, Role::List, "Legend"));
    let toggled = |h: &Harness<'_, Page>, name: &str| {
        let name = name.to_string();
        h.query_all_by(move |n| n.role() == Role::Button && n.label().as_deref() == Some(&name))
            .find(|n| n.accesskit_node().toggled().is_some())
            .map(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
    };
    assert_eq!(toggled(&h, "claude-opus-5-5"), Some(true));
    // A click hides Claude: the toggle is off, the chart drawn anew without it.
    let before = bars::geometry_builds();
    clear(&mut h);
    h.query_all_by(|n| {
        n.role() == Role::Button
            && n.label().as_deref() == Some("claude-opus-5-5")
            && n.toggled().is_some()
    })
    .next()
    .unwrap()
    .click();
    h.run();
    assert_eq!(
        usage_actions(&h),
        [UsageAction::Series("anthropic/claude-opus-5-5".into())]
    );
    assert_eq!(toggled(&h, "claude-opus-5-5"), Some(false));
    assert!(bars::geometry_builds() > before);
    assert!(bars::last_painted() <= low_view::usage::CHART_RECTS);
    idle(&mut h, "the stacked chart");
}

#[test]
fn where_it_went_lists_the_rows_largest_first_and_filters() {
    let mut h = page();
    assert!(has(&h, Role::List, "Where it went"));
    let cost = low_view::format::money(2.445);
    assert_eq!(
        value_of(&h, Role::Button, "claude-opus-5-5"),
        Some(format!("{cost}, 100 percent"))
    );
    assert_eq!(
        value_of(&h, Role::Button, "bonsai-2.5-27b").as_deref(),
        Some("Local")
    );
    click(&mut h, Role::Button, "gpt-6.2-sol");
    assert_eq!(
        usage_actions(&h),
        [UsageAction::Row("chatgpt/gpt-6.2-sol".into())]
    );
}

#[test]
fn cache_health_says_its_line_and_explains_itself() {
    let mut h = page();
    assert_eq!(
        value_of(&h, Role::Group, "Cache health").as_deref(),
        Some("62 percent of input cached, 6 avoidable misses, $1.08 re-read")
    );
    for words in [
        "Expired",
        "4 requests · 192K tok re-read · $0.864",
        "3.7M of the 3.9M tokens expected from the cache were cached (95 %)",
        "Saved $13.95 against uncached prices",
    ] {
        assert!(has_value(&h, words), "{words}");
    }
    assert!(has_value(&h, "3,680,000"), "the cached tokens in full");
    click(&mut h, Role::Button, usage::WHAT_IS_THIS);
    assert!(has_value(&h, low_view::usage::CACHE_HELP[0]));
    idle(&mut h, "the cache help");
}

#[test]
fn the_table_has_exact_tokens_and_the_cached_share() {
    let h = page();
    assert!(has(&h, Role::ColumnHeader, "Input"));
    assert!(has(&h, Role::ColumnHeader, "Output"));
    assert!(has(&h, Role::ColumnHeader, "Cached"));
    let v = value_of(&h, Role::Row, "claude-opus-5-5").unwrap();
    assert!(v.contains("Input 3,281,000"), "{v}");
    assert!(v.contains("Output 52,000"), "{v}");
    assert!(v.contains("Cached 94 %"), "{v}");
}

#[test]
fn a_year_draws_when_you_work_and_a_day_narrows_to_it() {
    let mut m = AppModel::new(true);
    shown(&mut m);
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Range(
        low_types::UsageRange::Year,
    ))));
    let mut s = summary("by_model");
    let day = s.series[0].clone();
    let first = low_view::usage::day_number("2025-11-30").unwrap();
    s.from = "2025-11-30".into();
    s.series = (0..365)
        .map(|i| low_types::UsagePoint {
            key: low_view::usage::day_of_number(first + i),
            ..day.clone()
        })
        .collect();
    m.apply(answer(UsageOutcome::Summary(Ok(s))));
    let mut h = harness(m);
    assert!(has(&h, Role::Image, "When you work"));
    assert!(
        value_of(&h, Role::Image, "When you work")
            .is_some_and(|v| v.starts_with("365 active days. Busiest: "))
    );
    // The chart draws the year by the week, within its rectangles.
    assert!(
        h.query_all_by(|n| n.role() == Role::Image
            && n.label().is_some_and(|l| l.starts_with("Cost per week")))
            .next()
            .is_some()
    );
    assert!(bars::last_painted() <= low_view::usage::CHART_RECTS);
    idle(&mut h, "a year with its calendar");
    // Keys: focus it, Enter picks the busiest day, Esc goes back to the year.
    clear(&mut h);
    h.query_all_by(|n| n.role() == Role::Image && n.label().as_deref() == Some("When you work"))
        .next()
        .unwrap()
        .focus();
    h.run();
    h.key_press(Key::ArrowLeft);
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let acts = usage_actions(&h);
    assert!(matches!(&acts[..], [UsageAction::Day(_)]), "{acts:?}");
    assert!(h.state().model.usage.undo.is_some());
}

#[test]
fn a_drag_over_the_bars_narrows_and_esc_undoes_it() {
    let mut h = page();
    let name = "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25 Nov";
    let r = h.get_by_label(name).accesskit_node().raw_bounds().unwrap();
    let y = ((r.y0 + r.y1) / 2.0) as f32;
    let at = |f: f64| egui::pos2((r.x0 + (r.x1 - r.x0) * f) as f32, y);
    clear(&mut h);
    h.hover_at(at(0.1));
    h.run();
    h.drag_at(at(0.1));
    h.run();
    h.hover_at(at(0.5));
    h.run();
    h.hover_at(at(0.6));
    h.run();
    h.drop_at(at(0.6));
    h.run();
    let acts = usage_actions(&h);
    assert!(
        matches!(&acts[..], [UsageAction::Span { first: 0, last: 4 }]),
        "{acts:?}"
    );
    assert!(h.state().model.usage.undo.is_some());
}

#[test]
fn the_drill_down_draws_the_waterfall_with_exact_figures() {
    let mut m = AppModel::new(true);
    let id = SessionId("20261129-0915-k3f9aq".into());
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Open {
        range: None,
        session: Some(id),
    })));
    m.apply(answer(UsageOutcome::Summary(Ok(summary("by_model")))));
    m.apply(answer(UsageOutcome::Records(Ok(records("records")))));
    let mut h = harness(m);
    assert_eq!(
        value_of(&h, Role::Image, "Requests of this session").as_deref(),
        Some("5 requests. None missed the cache")
    );
    let row = h
        .query_all_by(|n| n.role() == Role::Row)
        .next()
        .and_then(|n| n.accesskit_node().value())
        .unwrap();
    for part in [
        "Input 50,100",
        "Cached 48,000 · 95 %",
        "Output 412",
        "Took 8.4 s",
        "First token 0.9 s",
        "Speed 55 tok/s",
        "Cost $0.027",
    ] {
        assert!(row.contains(part), "{part}: {row}");
    }
    idle(&mut h, "the waterfall");
}

#[test]
fn the_links_and_popovers_do_what_they_say() {
    let mut h = page();
    click(&mut h, Role::Link, "See your limits");
    assert_eq!(
        h.state().actions,
        [UiAction::OpenUrl(low_types::CHATGPT_USAGE_URL.into())]
    );
    // "Add a price…": the row for gpt-x, copied.
    click(&mut h, Role::Button, "Add a price\u{2026}");
    click(&mut h, Role::Button, "Copy");
    match &h.state().actions[..] {
        [UiAction::Copy { text, .. }] => {
            assert!(text.contains("provider = \"openai\"") && text.contains("model = \"gpt-x\""))
        }
        a => panic!("{a:?}"),
    }
    // "Export…": what to write, then the save dialog.
    click(&mut h, Role::Button, usage::EXPORT);
    click(&mut h, Role::Button, "Rows as CSV");
    assert_eq!(
        h.state().effects,
        [Effect::Usage(UsageEffect::PickExport {
            what: ExportWhat::Rows,
            format: ExportFormat::Csv,
            name: "low-usage-2026-11-23-to-2026-11-29.csv".into(),
        })]
    );
    // The foot.
    click(&mut h, Role::Button, usage::OPEN_FOLDER);
    assert_eq!(h.state().effects, [Effect::Usage(UsageEffect::OpenFolder)]);
    click(&mut h, Role::Button, usage::REFRESH);
    assert_eq!(usage_actions(&h), [UsageAction::Refresh]);
}

#[test]
fn the_prices_dialog_says_its_date_and_why_it_cannot_update() {
    let mut m = AppModel::new(true);
    shown(&mut m);
    m.apply(AppAction::Clock {
        unix: 1_796_000_000,
        utc_offset: 0,
    });
    let mut h = harness(m);
    click(&mut h, Role::Button, usage::PRICES);
    assert_eq!(h.state().effects, [Effect::Usage(UsageEffect::Prices)]);
    let list: PriceList = serde_json::from_value(doc()["prices"].clone()).unwrap();
    feed(&mut h, answer(UsageOutcome::Prices(Ok(Box::new(list)))));
    assert!(has_value(&h, "Prices as of 29 Nov 2026 (shipped with LOW)"));
    assert!(has_value(&h, low_view::usage::NOT_CONFIGURED));
    let check = h.get_by_label("Check for latest prices");
    assert!(check.accesskit_node().is_disabled());
    assert!(has_value(
        &h,
        "[[prices]] row 2 (openai/gpt-y): `input` is negative; it is ignored"
    ));
    click(&mut h, Role::Button, "Close");
    assert_eq!(usage_actions(&h), [UsageAction::Prices(false)]);
}

#[test]
fn the_drill_down_lists_requests_and_pages_back() {
    let mut m = AppModel::new(true);
    let id = SessionId("20261129-0915-k3f9aq".into());
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Open {
        range: None,
        session: Some(id.clone()),
    })));
    m.apply(answer(UsageOutcome::Summary(Ok(summary("by_model")))));
    m.apply(answer(UsageOutcome::Records(Ok(records("records")))));
    let mut h = harness(m);
    assert!(has(&h, Role::Heading, "Why does the parser reject 007?"));
    assert!(has(&h, Role::List, "Requests"));
    let rows = h.query_all_by(|n| n.role() == Role::Row).count();
    assert_eq!(rows, 5);
    click(&mut h, Role::Button, "Show earlier");
    assert!(matches!(
        &h.state().effects[..],
        [Effect::Usage(UsageEffect::Records(q))] if q.before.as_deref() == Some("c1795944290000-202611-1180418")
    ));
    feed(
        &mut h,
        answer(UsageOutcome::Records(Ok(records("records_earlier")))),
    );
    assert_eq!(h.query_all_by(|n| n.role() == Role::Row).count(), 7);
    assert!(!has(&h, Role::Button, "Show earlier"));
    click(&mut h, Role::Button, "Copy resume command");
    assert_eq!(h.state().actions, [UiAction::CopyResumeCommand(id.clone())]);
    click(&mut h, Role::Button, "Open session");
    assert!(matches!(
        &h.state().actions[..],
        [UiAction::SelectSession { id: i, .. }] if *i == id
    ));
    // "‹ Usage" goes back to the totals.
    feed(&mut h, open());
    feed(
        &mut h,
        AppAction::Ui(UiAction::Usage(UsageAction::Open {
            range: None,
            session: Some(id.clone()),
        })),
    );
    feed(
        &mut h,
        answer(UsageOutcome::Summary(Ok(summary("by_model")))),
    );
    feed(
        &mut h,
        answer(UsageOutcome::Records(Ok(records("records")))),
    );
    click(&mut h, Role::Button, "\u{2039} Usage");
    assert_eq!(usage_actions(&h), [UsageAction::Back]);
    assert!(has(&h, Role::List, usage::TABLE));
}

// ---------------------------------------------------------------------------------------
// The words of cost elsewhere

fn state(stats: SessionStats, billing: Option<Billing>, price: Option<Rate>) -> AppState {
    let snap = low_types::Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: low_types::SessionInfo {
            id: SessionId("20261129-0915-k3f9aq".into()),
            cwd: "/projects/demo".into(),
            title: None,
            created: "2026-11-29T09:15:00Z".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: low_types::ContextMeter::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: low_types::PermissionMode::Ask,
        model: low_types::ModelRef::new("anthropic", "claude-opus-5-5"),
        reasoning: None,
        reasoning_control: None,
        stats,
        server: None,
        busy: false,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing,
        price,
    };
    AppState::new(&snap, false)
}

#[test]
fn the_status_line_and_the_inspector_say_who_pays() {
    let stats = |cost: f64, unpriced: u32| SessionStats {
        turns: 2,
        requests: 4,
        cost_usd: cost,
        unpriced,
        ..Default::default()
    };
    let rate = Rate {
        id: "shipped:2026-11-29:434e229b".into(),
        input: 4.0,
        output: 20.0,
        as_of: Some("2026-11-29".into()),
        ..Default::default()
    };
    let cases = [
        (
            stats(0.042, 0),
            Some(Billing::Metered),
            Some(rate.clone()),
            false,
            Some("$0.042"),
            Some("$0.042"),
        ),
        (
            stats(0.042, 3),
            Some(Billing::Metered),
            Some(rate.clone()),
            false,
            Some("$0.042 +"),
            Some("$0.042 · 3 requests have no price"),
        ),
        (
            stats(0.0, 4),
            Some(Billing::Metered),
            None,
            false,
            Some("no price"),
            Some("No price for this model"),
        ),
        (
            stats(0.0, 0),
            Some(Billing::Plan),
            None,
            false,
            Some("ChatGPT plan"),
            Some("Included in your ChatGPT plan"),
        ),
        (
            stats(0.0, 0),
            Some(Billing::Local),
            None,
            true,
            None,
            Some("Local"),
        ),
        // An older host: as before.
        (
            stats(0.042, 0),
            None,
            None,
            false,
            Some("$0.042"),
            Some("$0.042"),
        ),
        (stats(0.0, 0), None, None, true, None, None),
    ];
    for (st, billing, price, local, line, inspector) in cases {
        let s = state(st, billing, price.clone());
        assert_eq!(
            status_line::facts(&s, local).as_deref(),
            line,
            "{billing:?}"
        );
        let f = ModelFacts::of(&s, local, None, None);
        assert_eq!(f.cost.as_deref(), inspector, "{billing:?}");
        let price_row = f
            .session
            .iter()
            .find(|(l, _)| *l == "Price")
            .map(|(_, v)| v.as_str());
        assert_eq!(
            price_row,
            price
                .is_some()
                .then_some("$4 in / $20 out per million tokens · as of 29 Nov 2026")
        );
    }
    // Input tokens with the cached part, cache writes and reasoning when there are some.
    let mut st = stats(0.042, 0);
    st.usage = low_types::Usage {
        web_searches: 0,
        cache_write_reported: None,
        input: 900,
        cache_read: 48_000,
        cache_write: 900,
        output: 412,
        reasoning: Some(120),
        cache_write_long: None,
    };
    let f = ModelFacts::of(
        &state(st, Some(Billing::Metered), Some(rate)),
        false,
        None,
        None,
    );
    let row = |l: &str| {
        f.session
            .iter()
            .find(|(k, _)| *k == l)
            .map(|(_, v)| v.clone())
    };
    let tile = |l: &str| f.tiles.iter().find(|t| t.label == l).cloned().unwrap();
    assert_eq!(tile("Input").value.as_deref(), Some("49.8K"));
    assert_eq!(tile("Input").note, "48K cached");
    assert_eq!(row("Cache writes").as_deref(), Some("900"));
    assert_eq!(tile("Output").value.as_deref(), Some("412"));
    assert_eq!(row("Reasoning tokens").as_deref(), Some("120"));
}

// ---------------------------------------------------------------------------------------
// The words both apps say (usage-format.json)

fn format_doc() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/ui/usage-format.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The fixture's case of `section` named `case`.
fn case<'a>(doc: &'a serde_json::Value, section: &str, case: &str) -> &'a serde_json::Value {
    doc[section]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["case"] == case)
        .unwrap_or_else(|| panic!("{section}: {case}"))
}

fn str_of(v: &serde_json::Value) -> &str {
    v.as_str().unwrap()
}

/// The page on the week by model says the fixture's words: the tiles, Where it went,
/// Cache health, the table's columns and rows; the drill-down its requests and waterfall.
#[test]
fn the_page_says_what_usage_format_json_says() {
    let f = format_doc();
    let mut h = page();
    for t in case(&f, "tiles", "a week by model")["tiles"]
        .as_array()
        .unwrap()
    {
        assert_eq!(
            value_of(&h, Role::Button, str_of(&t["label"])).as_deref(),
            Some(str_of(&t["spoken"]))
        );
    }
    for r in case(&f, "where_rows", "by model, cost")["rows"]
        .as_array()
        .unwrap()
    {
        assert_eq!(
            value_of(&h, Role::Button, str_of(&r["label"])).as_deref(),
            Some(str_of(&r["spoken"])),
            "Where it went"
        );
    }
    let health = &case(&f, "cache_health", "a week by model")["health"];
    assert_eq!(
        value_of(&h, Role::Group, "Cache health").as_deref(),
        Some(str_of(&health["spoken"]))
    );
    for m in health["misses"].as_array().unwrap() {
        assert!(has_value(&h, str_of(&m["detail"])), "{m}");
    }
    for p in health["parts"].as_array().unwrap() {
        assert!(has_value(&h, str_of(&p["label"])), "{p}");
    }
    let cols: Vec<&str> = f["columns"]["table"]
        .as_array()
        .unwrap()
        .iter()
        .map(str_of)
        .collect();
    for c in &cols {
        assert!(has(&h, Role::ColumnHeader, c), "{c}");
    }
    let s = summary("by_model");
    for (i, r) in s.rows.iter().enumerate() {
        let c = case(&f, "row_cells", &format!("row {i}"));
        assert_eq!(
            value_of(&h, Role::Row, &r.label).as_deref(),
            Some(str_of(&c["spoken"]))
        );
    }
    // Speed's popover.
    click(&mut h, Role::Button, "Speed");
    for l in case(&f, "speed_lines", "each who pays")["lines"]
        .as_array()
        .unwrap()
    {
        assert!(has_value(&h, str_of(l)), "{l}");
    }

    // The drill-down.
    let mut m = AppModel::new(true);
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Open {
        range: None,
        session: Some(SessionId("20261129-0915-k3f9aq".into())),
    })));
    m.apply(answer(UsageOutcome::Summary(Ok(summary("by_model")))));
    m.apply(answer(UsageOutcome::Records(Ok(records("records")))));
    let h = harness(m);
    for i in 0..5 {
        let c = case(&f, "request_cells", &format!("request {i}"));
        assert_eq!(
            value_of(&h, Role::Row, str_of(&c["name"])).as_deref(),
            Some(str_of(&c["spoken"])),
            "request {i}"
        );
    }
    let w = case(&f, "waterfall_spoken", "no misses");
    assert_eq!(
        value_of(&h, Role::Image, "Requests of this session").as_deref(),
        Some(str_of(&w["spoken"]))
    );
    assert!(has_value(&h, str_of(&w["title"])));
    let session = records("records").session.unwrap();
    let totals = low_view::usage::session_totals(&session.totals, session.billing);
    assert!(has_value(&h, &totals), "{totals}");
}

/// D2-06's rules on the page's own data: bars are `clamp(slot × 0.6, 6, 40)` wide, and the
/// legend lists only the series above zero in the metric.
#[test]
fn bars_are_6_to_40_wide_and_the_legend_lists_only_series_above_zero() {
    use low_view::usage::{ChartMetric, bars, chart_series, legend};
    let s = summary("by_model");
    let (series, _) = chart_series(&s);
    for width in [120.0, 880.0, 4000.0] {
        let b = bars(&series, ChartMetric::Cost, false, None, width, 120.0);
        let slot = width / series.len().max(1) as f32;
        for r in &b.rects {
            if slot >= 10.0 {
                assert!((6.0..=40.0).contains(&r.w), "a bar {} wide in {width}", r.w);
            } else {
                assert!(r.w <= slot, "a bar wider than its slot");
            }
        }
    }
    let l = legend(&s.series_groups, ChartMetric::Cost, false);
    for &i in &l.shown {
        let g = &s.series_groups[i];
        assert!(
            g.totals.cost_usd.unwrap_or(0.0) > 0.0 || g.totals.api_equiv_usd.unwrap_or(0.0) > 0.0,
            "{} is listed with nothing in the metric",
            g.label
        );
    }
    assert_eq!(l.shown.len() + l.left_out.len(), s.series_groups.len());
}
