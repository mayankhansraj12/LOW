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
#[ignore = "F3 EGUI-U: outline-usage.txt has the page of frontier S3; un-ignore once drawn"]
fn the_page_draws_outline_usage_txt() {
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
        .with_size(vec2(1180.0, 1400.0))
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

#[test]
fn the_totals_card_reads_each_cell_and_class() {
    let h = page();
    let named = |name: &str| -> Option<String> {
        let name = name.to_string();
        h.query_all_by(move |n| n.role() == Role::Label && n.label().as_deref() == Some(&name))
            .next()
            .and_then(|n| n.accesskit_node().value())
    };
    assert_eq!(
        named("Tokens read").as_deref(),
        Some("5.9M, 3.7M from cache")
    );
    assert_eq!(named("Requests").as_deref(), Some("412, 3 retried"));
    assert_eq!(named("Local").as_deref(), Some("1.9M read, 88K written"));
    assert_eq!(
        named("12 requests have no price").as_deref(),
        Some("124K tokens")
    );
    assert!(has_value(&h, "ChatGPT plan: about $0.548 at API prices"));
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
    // Tokens read with what was written to the cache, and reasoning when there is some.
    let mut st = stats(0.042, 0);
    st.usage = low_types::Usage {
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
    assert_eq!(
        row("Tokens read").as_deref(),
        Some("49.8K · 48K from cache · 900 written to cache")
    );
    assert_eq!(row("Reasoning tokens").as_deref(), Some("120"));
}
