//! Usage's page logic on the summary the apps' tests use (`usage-summary.json`), every
//! word checked against what `usage-format.json` has for that case.

use super::*;
use crate::app::action::{AppAction, Outcome};
use crate::app::terminal::Page;
use crate::app::usage::UsageOutcome;
use low_types::{UsagePage, UsageSummary};
use serde_json::Value;

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ui")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A model on the Usage page with the week by model loaded.
fn loaded() -> AppModel {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Open {
        range: None,
        session: None,
    })));
    let s: UsageSummary =
        serde_json::from_value(fixture("usage-summary.json")["by_model"].clone()).unwrap();
    m.apply(AppAction::Done(Outcome::Usage(UsageOutcome::Summary(Ok(
        Box::new(s),
    )))));
    m
}

fn state() -> TerminalState {
    TerminalState {
        page: Page::Usage,
        ..TerminalState::default()
    }
}

fn find<'a>(items: &'a [Item], id: &str) -> &'a Item {
    items.iter().find(|i| i.id == id).unwrap_or_else(|| {
        panic!(
            "no {id} in {:?}",
            items.iter().map(|i| &i.id).collect::<Vec<_>>()
        )
    })
}

/// The case of a list in usage-format.json.
fn case<'a>(doc: &'a Value, list: &str, name: &str) -> &'a Value {
    doc[list]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["case"] == name)
        .unwrap_or_else(|| panic!("no case {name} in {list}"))
}

#[test]
fn every_word_on_the_page_is_usage_format_s() {
    let m = loaded();
    let t = state();
    let items = items(&m, &t);
    let doc = fixture("usage-format.json");
    assert_eq!(
        find(&items, "range").value,
        "Today  [7 days]  30 days  Year  All"
    );
    // The tiles.
    let tiles = case(&doc, "tiles", "a week by model")["tiles"]
        .as_array()
        .unwrap();
    for (n, want) in tiles.iter().enumerate() {
        let tile = find(&items, &format!("tile:{n}"));
        assert_eq!(tile.label, want["label"].as_str().unwrap());
        assert_eq!(tile.value, want["value"].as_str().unwrap());
        let notes: Vec<&str> = [
            want["note"].as_str().unwrap(),
            want["note2"].as_str().unwrap(),
        ]
        .into_iter()
        .filter(|n| !n.is_empty())
        .collect();
        assert_eq!(tile.lines, notes, "{}", tile.label);
    }
    // Not in the total.
    let lines = case(&doc, "class_lines", "a week by model")["lines"]
        .as_array()
        .unwrap();
    for (id, want) in ["class:local", "class:plan", "class:noprice"]
        .iter()
        .zip(lines)
    {
        let item = find(&items, id);
        assert_eq!(item.label, want["name"].as_str().unwrap());
        assert!(item.value.starts_with(want["detail"].as_str().unwrap()));
    }
    // The chart's sentence.
    let name = case(&doc, "chart_name", "a week by model, cost")["name"]
        .as_str()
        .unwrap();
    let chart = find(&items, "chart");
    assert_eq!(chart.label, "Cost by day");
    assert_eq!(chart.lines[0], name);
    assert_eq!(
        chart.value,
        "▲ Wed 25 Nov: $0.534 · 3 requests have no price"
    );
    // Where it went.
    let rows = case(&doc, "where_rows", "by model, cost")["rows"]
        .as_array()
        .unwrap();
    for want in rows {
        let item = find(&items, &format!("where:{}", want["key"].as_str().unwrap()));
        assert_eq!(item.label, want["label"].as_str().unwrap());
        assert_eq!(item.value, want["text"].as_str().unwrap());
    }
    // Cache health.
    let h = &case(&doc, "cache_health", "a week by model")["health"];
    let cache = find(&items, "cache");
    assert_eq!(cache.value, h["line"].as_str().unwrap());
    assert_eq!(cache.lines[0], h["expected"].as_str().unwrap());
    for (n, miss) in h["misses"].as_array().unwrap().iter().enumerate() {
        let line = &cache.lines[cache.lines.len() - h["misses"].as_array().unwrap().len() + n];
        assert_eq!(
            *line,
            format!(
                "{} · {}",
                miss["name"].as_str().unwrap(),
                miss["detail"].as_str().unwrap()
            )
        );
    }
    // The foot.
    assert_eq!(
        find(&items, "foot").label,
        doc["estimate_foot"].as_str().unwrap()
    );
    // The table.
    assert_eq!(
        find(&items, "group").value,
        "[Model]  Project  Provider  Day  Session"
    );
    assert_eq!(find(&items, "row:anthropic/claude-opus-5-5").value, "$2.45");
    assert_eq!(
        find(&items, "row:chatgpt/gpt-6.2-sol").value,
        "Plan · ~$0.548"
    );
}

#[test]
fn the_chart_s_cursor_narrows_and_esc_undoes_it() {
    let mut m = loaded();
    let mut t = state();
    let chart = find(&items(&m, &t), "chart").clone();
    // From the highest bar, ← goes to the day before.
    assert_eq!(cursor(&m.usage, &t), Some(2));
    input(&m, &mut t, &chart, Input::Act('←'));
    assert_eq!(cursor(&m.usage, &t), Some(1));
    let step = input(&m, &mut t, &chart, Input::Enter);
    assert_eq!(step, Step::Do(vec![UiAction::Usage(UsageAction::Bar(1))]));
    let Step::Do(actions) = step else {
        unreachable!()
    };
    for a in actions {
        m.apply(AppAction::Ui(a));
    }
    assert_eq!(m.usage.query.from.as_deref(), Some("2026-11-24"));
    // Esc undoes the narrowing, before it leaves the page.
    let esc = input(&m, &mut t, &chart, Input::Act('\u{1b}'));
    assert_eq!(esc, Step::Do(vec![UiAction::Usage(UsageAction::Undo)]));
    let Step::Do(actions) = esc else {
        unreachable!()
    };
    for a in actions {
        m.apply(AppAction::Ui(a));
    }
    assert_eq!(m.usage.range(), Some(UsageRange::Week));
    // A span: v, →, → and Enter.
    let chart = find(&items(&m, &t), "chart").clone();
    input(&m, &mut t, &chart, Input::Act('v'));
    input(&m, &mut t, &chart, Input::Act('→'));
    input(&m, &mut t, &chart, Input::Act('→'));
    assert_eq!(find(&items(&m, &t), "chart").value, "▲ Wed 25 to Fri 27");
    assert_eq!(
        input(&m, &mut t, &chart, Input::Enter),
        Step::Do(vec![UiAction::Usage(UsageAction::Span {
            first: 2,
            last: 4
        })])
    );
}

#[test]
fn letters_change_the_range_metric_stack_and_group() {
    let m = loaded();
    let mut t = state();
    let any = find(&items(&m, &t), "tile:0").clone();
    let one = |t: &mut TerminalState, c: char| input(&m, t, &any, Input::Act(c));
    assert_eq!(
        one(&mut t, '3'),
        Step::Do(vec![UiAction::Usage(UsageAction::Range(UsageRange::Month))])
    );
    assert_eq!(
        one(&mut t, 'm'),
        Step::Do(vec![UiAction::Usage(UsageAction::Metric(
            ChartMetric::Tokens
        ))])
    );
    assert_eq!(
        one(&mut t, 'k'),
        Step::Do(vec![UiAction::Usage(UsageAction::Stack(Some(
            SeriesBy::Model
        )))])
    );
    assert_eq!(
        one(&mut t, 'g'),
        Step::Do(vec![UiAction::Usage(UsageAction::Group(
            UsageGroup::Project
        ))])
    );
    assert_eq!(
        one(&mut t, 'p'),
        Step::Do(vec![UiAction::Usage(UsageAction::Prices(true))])
    );
    // The Speed tile lists the speeds by who pays.
    let speed = find(&items(&m, &t), "tile:3").clone();
    let Step::Show { title, text } = input(&m, &mut t, &speed, Input::Enter) else {
        panic!("Speed shows its lines");
    };
    assert_eq!(title, "Speed by who pays");
    assert!(text.starts_with("Metered · 39 tok/s"), "{text}");
    // A tile with a metric makes it the chart's.
    let tokens = find(&items(&m, &t), "tile:1").clone();
    assert_eq!(
        input(&m, &mut t, &tokens, Input::Enter),
        Step::Do(vec![UiAction::Usage(UsageAction::Metric(
            ChartMetric::Tokens
        ))])
    );
}

#[test]
fn an_export_asks_for_a_path_then_the_host_writes_that_file() {
    let m = loaded();
    let mut t = state();
    let any = find(&items(&m, &t), "range").clone();
    let Step::Edit(Editor::Choice { choices, .. }) = input(&m, &mut t, &any, Input::Act('x'))
    else {
        panic!("x opens the export menu");
    };
    let words: Vec<&str> = choices.iter().map(|(w, _)| w.as_str()).collect();
    assert_eq!(
        words,
        [
            "Rows as CSV",
            "Rows as JSON",
            "Requests as CSV",
            "Requests as JSON"
        ]
    );
    let Step::Edit(Editor::Text { text, .. }) = input(&m, &mut t, &any, Input::Pick(1)) else {
        panic!("a path field");
    };
    assert_eq!(text, "./low-usage-2026-11-23-to-2026-11-29.json");
    assert_eq!(
        input(&m, &mut t, &any, Input::Text("/tmp/u.json".into())),
        Step::Ask(Ask::Run(Effect::Usage(UsageEffect::Export {
            query: m.usage.query.clone(),
            what: ExportWhat::Rows,
            format: ExportFormat::Json,
            path: "/tmp/u.json".into(),
        })))
    );
    // A key after the popup closed is the page's again.
    assert_eq!(
        input(&m, &mut t, &any, Input::Enter),
        Step::Do(vec![UiAction::Usage(UsageAction::Range(UsageRange::Month))])
    );
}

#[test]
fn filters_are_a_menu_of_menus() {
    let m = loaded();
    let mut t = state();
    let f = find(&items(&m, &t), "filters").clone();
    assert_eq!(
        f.value,
        "All projects   All models   All providers   All kinds   [ ] Current prices"
    );
    assert!(matches!(
        input(&m, &mut t, &f, Input::Enter),
        Step::Edit(Editor::Choice { .. })
    ));
    let Step::Edit(Editor::Choice { choices, .. }) = input(&m, &mut t, &f, Input::Pick(1)) else {
        panic!("the models");
    };
    assert_eq!(choices[0].0, "All models");
    let at = choices
        .iter()
        .position(|(w, _)| w == "anthropic/claude-opus-5-5")
        .unwrap();
    assert_eq!(
        input(&m, &mut t, &f, Input::Pick(at)),
        Step::Do(vec![UiAction::Usage(UsageAction::Model(Some(
            "anthropic/claude-opus-5-5".into()
        )))])
    );
    input(&m, &mut t, &f, Input::Enter);
    assert_eq!(
        input(&m, &mut t, &f, Input::Pick(4)),
        Step::Do(vec![UiAction::Usage(UsageAction::Reprice(true))])
    );
}

#[test]
fn a_session_s_requests_and_prices_replace_the_page() {
    let mut m = loaded();
    let mut t = state();
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Row(
        "anthropic/claude-opus-5-5".into(),
    ))));
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Group(
        UsageGroup::Session,
    ))));
    let doc = fixture("usage-summary.json");
    let page: UsagePage = serde_json::from_value(doc["records"].clone()).unwrap();
    let id = page.records[0].root_session().unwrap().clone();
    m.usage.session = Some(id.clone());
    m.apply(AppAction::Done(Outcome::Usage(UsageOutcome::Records(Ok(
        Box::new(page),
    )))));
    let items = items(&m, &t);
    let back = find(&items, "back");
    assert_eq!(back.label, "‹ Usage");
    let wf = find(&items, "waterfall");
    let fmt = fixture("usage-format.json");
    let want = fmt["waterfall_spoken"].as_array().unwrap()[0]["spoken"]
        .as_str()
        .unwrap();
    assert_eq!(wf.value, want);
    assert!(items.iter().any(|i| i.id == "req:0"));
    let resume = find(&items, "resume").clone();
    assert_eq!(
        input(&m, &mut t, &resume, Input::Act('c')),
        Step::Ask(Ask::Copy(format!("low --resume {id}")))
    );
    assert_eq!(
        input(&m, &mut t, &resume, Input::Act('\u{1b}')),
        Step::Do(vec![UiAction::Usage(UsageAction::Back)])
    );
    // Prices.
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Back)));
    m.apply(AppAction::Ui(UiAction::Usage(UsageAction::Prices(true))));
    let list: low_types::PriceList = serde_json::from_value(doc["prices"].clone()).unwrap();
    m.apply(AppAction::Done(Outcome::Usage(UsageOutcome::Prices(Ok(
        Box::new(list),
    )))));
    let items = super::items(&m, &t);
    assert!(
        find(&items, "prices.head")
            .label
            .starts_with("Prices as of ")
    );
    let update = find(&items, "update").clone();
    assert_eq!(update.value, "Check for latest prices");
    assert_eq!(
        update.disabled.as_deref(),
        Some("Price updates are not set up in this build.")
    );
    // Never asked by itself, and not asked while the build cannot.
    assert_eq!(
        input(&m, &mut t, &update, Input::Act('u')),
        Step::Say("Price updates are not set up in this build.".into())
    );
    assert_eq!(
        input(&m, &mut t, &update, Input::Act('\u{1b}')),
        Step::Do(vec![UiAction::Usage(UsageAction::Prices(false))])
    );
}

/// `tests/fixtures/ui/tui/outline-usage.txt`: the page on the week by model.
#[test]
fn the_outline_of_usage_is_its_parts() {
    let m = loaded();
    let body = super::super::outline(&items(&m, &state()));
    let text = format!(
        "# The terminal's Usage (plan-tui-settings 3.16), on the week by model \
         (usage-summary.json, by_model).\n# Format: low_view::outline. Written by low_view's \
         terminal usage test (LOW_BLESS=1).\n\n{body}"
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ui/tui/outline-usage.txt");
    if std::env::var_os("LOW_BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap_or_default(),
        text,
        "run LOW_BLESS=1 cargo test -p low-view terminal::usage"
    );
}
