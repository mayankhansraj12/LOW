use super::*;
use crate::app::action::{AppAction, Outcome};
use crate::app::settings::{
    Applies, Control, Layer, Layers, Loaded, Scope, SettingsAction, SettingsOutcome, Shows, Store,
};
use serde_json::{Value, json};
use std::path::Path;

/// A model with Settings loaded: config.toml as `config`, LOW's defaults beside it.
fn loaded(config: Value, layers: Layers) -> AppModel {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
        Box::new(Loaded {
            config,
            theme: "low-dark".into(),
            layers,
            ..Loaded::default()
        }),
    ))));
    m
}

fn defaults() -> Value {
    json!({
        "ui": {"frontend": "tui", "mouse": true, "intro": "once", "theme": "low-dark"},
        "tools": {"web_search": true},
        "attachments": {"image_detail": "auto", "pdf": "auto", "strip_metadata": true,
                        "max_file_mb": 30, "keep_days": 7},
        "usage": {"record": true},
        "context": {"warn_pct": 70, "compact_pct_local": 90, "compact_pct_cloud": 80,
                    "auto_compact": true, "max_read_secs_per_result": 15.0,
                    "cloud_result_cap": 10000, "cloud_max_tokens": 200000},
        "memory": {"files": ["LOW.md", "AGENTS.md"], "budget_local": 2000, "budget_cloud": 8000},
        "cache": {"stable_ttl": "1h", "tail_ttl": "5m"},
        "agent": {"narrate": "on"},
    })
}

fn find<'a>(items: &'a [Item], id: &str) -> &'a Item {
    items
        .iter()
        .find(|i| i.id == id)
        .unwrap_or_else(|| panic!("no item {id}"))
}

fn state(page: Page) -> TerminalState {
    TerminalState {
        page,
        ..TerminalState::default()
    }
}

#[test]
fn every_row_is_on_one_page_and_every_slot_is_a_row() {
    let all: Vec<&Row> = settings::ROWS.iter().chain(ROWS_TERMINAL).collect();
    assert_eq!(ROWS_TERMINAL.len(), 33);
    for r in &all {
        let pages: Vec<Page> = NAV
            .iter()
            .copied()
            .filter(|p| layout(*p).iter().any(|g| g.slots.contains(&r.id)))
            .collect();
        assert_eq!(pages.len(), 1, "{} is on {pages:?}", r.id);
        if r.shows == Shows::Apps {
            assert_eq!(pages[0], Page::DesktopApp, "{}", r.id);
        }
    }
    for p in NAV {
        for g in layout(*p) {
            for slot in g.slots {
                assert!(
                    slot.starts_with('+') || row(slot).is_some(),
                    "{slot} on {p:?} is no row"
                );
            }
        }
    }
    // The 33 rows are keys of config.toml that no app had a control for. The apps take
    // all but four (owner decision Q2, and the bell of plan-windows-shell 2.6); those four
    // are the terminal's own.
    let own = ["ui.frontend", "ui.mouse", "ui.intro", "ui.bell"];
    for r in ROWS_TERMINAL {
        let want = if own.contains(&r.id) {
            Shows::Terminal
        } else if r.id == "app.editor" {
            Shows::Apps
        } else {
            Shows::All
        };
        assert_eq!(r.shows, want, "{}", r.id);
        assert!(matches!(r.store, Store::Config(k) if k == r.id), "{}", r.id);
        assert!(settings::row_by_id(r.id).is_none(), "{} is in ROWS", r.id);
    }
    assert_eq!(NAV.len(), 16);
}

#[test]
fn a_word_finds_its_page() {
    assert_eq!(Page::find("prov"), Some(Page::Section(Section::Providers)));
    assert_eq!(Page::find("MCP"), Some(Page::Section(Section::Mcp)));
    assert_eq!(
        Page::find("keys"),
        Some(Page::Section(Section::Keybindings))
    );
    assert_eq!(
        Page::find("local"),
        Some(Page::Section(Section::LocalModels))
    );
    assert_eq!(Page::find("desktop-app"), Some(Page::DesktopApp));
    assert_eq!(Page::find("cache"), None);
    assert_eq!(
        page_of("context.warn_pct"),
        Some(Page::Section(Section::Context))
    );
}

#[test]
fn sub_agents_on_this_computer_say_what_the_loaded_model_allows() {
    let value = |config: Value, now: Option<(&str, u32)>| {
        let m = loaded(config, Layers::default());
        let t = TerminalState {
            local_agents: now.map(|(m, n)| (m.to_string(), n)),
            ..state(Page::Section(Section::Advanced))
        };
        let items = items(&m, &t, t.page);
        let item = find(&items, "agents.local_parallel");
        assert_eq!(
            (item.kind, item.label.as_str()),
            (Kind::Fact, "On this computer")
        );
        item.value.clone()
    };
    let mut on = defaults();
    on["agents"]["local"] = json!(true);
    assert_eq!(
        value(defaults(), Some(("qwen3-8b", 3))),
        "Off for local models"
    );
    assert_eq!(
        value(on.clone(), None),
        "Chosen when a local model is loaded"
    );
    assert_eq!(
        value(on.clone(), Some(("qwen3-8b", 1))),
        "One at a time on this computer"
    );
    assert_eq!(
        value(on.clone(), Some(("qwen3-8b", 0))),
        "One at a time on this computer"
    );
    assert_eq!(
        value(on, Some(("qwen3-8b", 3))),
        "Up to 3 at once with qwen3-8b"
    );
}

#[test]
fn general_shows_its_rows_in_words_with_their_marks() {
    let mut config = defaults();
    config["attachments"]["image_detail"] = json!("standard");
    let layers = Layers {
        defaults: defaults(),
        user: json!({"attachments": {"image_detail": "standard"}}),
        ..Layers::default()
    };
    let m = loaded(config, layers);
    let t = state(Page::Section(Section::General));
    let items = items(&m, &t, t.page);
    let detail_row = find(&items, "attachments.image_detail");
    assert_eq!(detail_row.kind, Kind::Choice);
    assert_eq!(detail_row.value, "Standard");
    assert!(detail_row.marks.changed);
    assert_eq!(detail_row.marks.source, Source::User);
    let mouse = find(&items, "ui.mouse");
    assert_eq!(
        (mouse.kind, mouse.value.as_str()),
        (Kind::Toggle(true), "on")
    );
    assert!(!mouse.marks.changed);
    assert_eq!(find(&items, "attachments.keep_days").value, "7 days");
    assert_eq!(find(&items, "ui.frontend").value, words::TERMINAL_INTERFACE);
    // The inspector: value, default, choices, where it is kept, when it applies.
    let d = detail(&m, &t, detail_row);
    let fact = |n: &str| d.facts.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    assert_eq!(fact("Default").as_deref(), Some("Automatic"));
    assert_eq!(fact("Choices").as_deref(), Some("Automatic · Standard"));
    assert_eq!(fact("Stored in").as_deref(), Some("config.toml"));
    assert_eq!(
        fact("Applies").as_deref(),
        Some("to sessions opened afterwards")
    );
    let (_, facts) = foot(&d);
    assert_eq!(
        facts,
        "Default Automatic · config.toml [attachments] image_detail · new sessions"
    );
    // The headings are the plan's groups, in order.
    let headings: Vec<&str> = items
        .iter()
        .filter(|i| i.kind == Kind::Heading)
        .map(|i| i.label.as_str())
        .collect();
    assert_eq!(
        headings,
        [
            "This terminal",
            "Tools",
            "Attached files",
            "Usage history",
            "The low command",
            "Updates"
        ]
    );
}

#[test]
fn keys_on_general_become_the_reducer_s_actions() {
    let layers = Layers {
        defaults: defaults(),
        ..Layers::default()
    };
    let mut m = loaded(defaults(), layers);
    let mut t = state(Page::Section(Section::General));
    let items = items(&m, &t, t.page);
    let set = |key: &str, value: Value| {
        Step::Do(vec![UiAction::Settings(SettingsAction::Set {
            key: key.into(),
            value,
        })])
    };
    // A toggle switches on Enter and on Space.
    let web = find(&items, "tools.web_search").clone();
    assert_eq!(
        input(&m, &mut t, &web, Input::Space),
        set("tools.web_search", json!(false))
    );
    // A choice opens its popup on the value, then the pick is written.
    let pdf = find(&items, "attachments.pdf").clone();
    let Step::Edit(Editor::Choice { choices, at, .. }) = input(&m, &mut t, &pdf, Input::Enter)
    else {
        panic!("a choice opens a popup");
    };
    assert_eq!(at, 0);
    assert_eq!(choices[0], ("Automatic".into(), Some("default".into())));
    assert_eq!(
        input(&m, &mut t, &pdf, Input::Pick(2)),
        set("attachments.pdf", json!("text"))
    );
    // A number is checked before it is written.
    let mb = find(&items, "attachments.max_file_mb").clone();
    assert!(matches!(
        input(&m, &mut t, &mb, Input::Enter),
        Step::Edit(Editor::Number { min: 1, max: 1024, ref text, .. }) if text == "30"
    ));
    assert_eq!(
        input(&m, &mut t, &mb, Input::Text("2000".into())),
        Step::Say("Type a whole number from 1 to 1024.".into())
    );
    assert_eq!(
        input(&m, &mut t, &mb, Input::Text("64".into())),
        set("attachments.max_file_mb", json!(64))
    );
    // Reset: an unchanged row says so; `e` opens the file at the key.
    assert_eq!(
        input(&m, &mut t, &mb, Input::Reset),
        Step::Say(words::ALREADY_DEFAULT.into())
    );
    m.settings.facts.config_file = "/home/ada/.config/low/config.toml".into();
    assert_eq!(
        input(&m, &mut t, &mb, Input::Act('e')),
        Step::Ask(Ask::Edit {
            file: "/home/ada/.config/low/config.toml".into(),
            key: Some("attachments.max_file_mb".into()),
        })
    );
    // A link goes to its screen.
    let usage = find(&items, "+open-usage").clone();
    assert_eq!(
        input(&m, &mut t, &usage, Input::Enter),
        Step::Ask(Ask::Go(Page::Usage))
    );
    // The variable that turns the mouse off for this run says so.
    t.env.insert("LOW_TUI_MOUSE".into(), "0".into());
    let items = super::items(&m, &t, t.page);
    let mouse = find(&items, "ui.mouse");
    assert_eq!(mouse.tag.as_deref(), Some("LOW_TUI_MOUSE"));
    assert!(
        mouse
            .disabled
            .as_deref()
            .unwrap()
            .contains("LOW_TUI_MOUSE=0")
    );
}

#[test]
fn the_storage_row_cleans_up_after_asking() {
    let mut m = loaded(defaults(), Layers::default());
    let mut t = state(Page::Section(Section::General));
    assert_eq!(t.reads(t.page), [Effect::Terminal(TerminalEffect::Storage)]);
    done(
        &mut t,
        &TerminalOutcome::Storage(Ok(StoreUsage {
            files: 37,
            bytes: 214_000_000,
            unused_files: 12,
            unused_bytes: 38_000_000,
        })),
    );
    let items = items(&m, &t, t.page);
    assert_eq!(
        find(&items, "attachments.storage").value,
        "214 MB in 37 files · 12 are in no chat"
    );
    let clean = find(&items, "attachments.storage#clean").clone();
    let Step::Confirm(c) = input(&m, &mut t, &clean, Input::Enter) else {
        panic!("clean-up asks first");
    };
    assert_eq!(c.question, "Remove 12 files that no chat uses (38 MB)?");
    assert_eq!(
        *c.then,
        Step::Ask(Ask::Run(Effect::Terminal(TerminalEffect::CleanUp)))
    );
    m.settings.error = Some("Could not save".into());
    let items = super::items(&m, &t, t.page);
    assert_eq!(items[0].kind, Kind::Banner(Level::Error));
}

#[test]
fn context_shows_a_project_s_value_and_writes_only_your_own() {
    let mut project = json!({});
    project["context"] = json!({"compact_pct_cloud": 75});
    let layers = Layers {
        defaults: defaults(),
        user: json!({}),
        project: vec![Layer {
            scope: Scope::Project,
            file: "/work/api/.low/settings.toml".into(),
            values: project,
            trusted: true,
            error: None,
        }],
        folder: Some("/work/api".into()),
        ..Layers::default()
    };
    let m = loaded(defaults(), layers);
    let mut t = state(Page::Section(Section::Context));
    t.memory = vec![
        MemoryFile {
            path: "~/.config/low/LOW.md".into(),
            tokens: Some(212),
        },
        MemoryFile {
            path: "LOW.local.md".into(),
            tokens: None,
        },
    ];
    let items = items(&m, &t, t.page);
    let cloud = find(&items, "context.compact_pct_cloud").clone();
    assert_eq!(cloud.value, "75 %");
    assert_eq!(cloud.tag.as_deref(), Some("this project"));
    assert!(cloud.marks.changed);
    let d = detail(&m, &t, &cloud);
    assert!(d.facts.contains(&("Set by".into(), "this project".into())));
    assert!(
        d.facts
            .contains(&("Yours".into(), "80 %  (config.toml)".into()))
    );
    assert_eq!(
        find(&items, "context.max_read_secs_per_result").value,
        "15 s"
    );
    assert_eq!(find(&items, "memory#LOW.local.md").value, words::NOT_THERE);
    assert_eq!(find(&items, "memory.files#LOW.md").kind, Kind::Entry);
    // `e` on the project's value opens the project's file; LOW never writes it.
    assert_eq!(
        input(&m, &mut t, &cloud, Input::Act('e')),
        Step::Ask(Ask::Edit {
            file: "/work/api/.low/settings.toml".into(),
            key: Some("context.compact_pct_cloud".into()),
        })
    );
    // A list entry is removed with `x`.
    let agents = find(&items, "memory.files#AGENTS.md").clone();
    assert_eq!(
        input(&m, &mut t, &agents, Input::Act('x')),
        Step::Do(vec![UiAction::Settings(SettingsAction::Set {
            key: "memory.files".into(),
            value: json!(["LOW.md"]),
        })])
    );
    // Seconds of reading take a decimal.
    let secs = find(&items, "context.max_read_secs_per_result").clone();
    assert_eq!(
        input(&m, &mut t, &secs, Input::Text("7.5".into())),
        Step::Do(vec![UiAction::Settings(SettingsAction::Set {
            key: "context.max_read_secs_per_result".into(),
            value: json!(7.5),
        })])
    );
}

#[test]
fn in_this_project_for_you_a_row_shows_its_file_s_value() {
    let layers = Layers {
        defaults: defaults(),
        folder: Some("/work/api".into()),
        ..Layers::default()
    };
    let mut m = loaded(defaults(), layers);
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Scope(
        Scope::ProjectLocal,
    ))));
    let t = state(Page::Section(Section::Context));
    let items = items(&m, &t, t.page);
    assert_eq!(items[0].kind, Kind::Banner(Level::Info));
    assert!(
        items[0]
            .label
            .contains("/work/api/.low/settings.local.toml")
    );
    assert_eq!(
        find(&items, "context.warn_pct").value,
        "not set · yours: 70 %"
    );
    // A row a project cannot hold is dim, with the reason.
    let cache = find(&items, "cache.tail_ttl");
    assert_eq!(cache.disabled.as_deref(), Some(words::YOUR_SETTINGS_ONLY));
}

#[test]
fn search_finds_rows_by_label_help_and_key() {
    let m = loaded(defaults(), Layers::default());
    let t = state(Page::Section(Section::General));
    let hits = search(&m, &t, "warn_pct");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "Context › Warn at");
    let hits = search(&m, &t, "cached");
    assert!(hits.iter().any(|h| h.item.id == "cache.stable_ttl"));
    assert!(search(&m, &t, "xyzzy").is_empty());
}

#[test]
fn problems_are_worded_as_the_plan_says() {
    let n = Editor::Number {
        unit: "%",
        min: 0,
        max: 100,
        float: false,
        text: String::new(),
    };
    assert_eq!(
        problem(&n, "170").as_deref(),
        Some("Type a whole number from 0 to 100.")
    );
    assert_eq!(problem(&n, "70"), None);
    let f = Editor::Number {
        unit: "s",
        min: 0,
        max: 1000,
        float: true,
        text: String::new(),
    };
    assert_eq!(problem(&f, "-1").as_deref(), Some(words::SECONDS));
    assert_eq!(
        problem(&Editor::Chord, "ctrl+").as_deref(),
        Some(words::NOT_CHORD)
    );
    assert_eq!(problem(&Editor::Chord, "ctrl+shift+p"), None);
}

// ---------------------------------------------------------------------------------------
// The fixtures
// ---------------------------------------------------------------------------------------

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/ui/{name}"))
}

/// Compare `want` with the fixture, writing it with `LOW_BLESS=1`.
fn check(name: &str, want: &str) {
    let path = fixture(name);
    if std::env::var_os("LOW_BLESS").is_some() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(&path, want).unwrap();
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == want,
        "{name} is not what low_view::app::terminal says; run LOW_BLESS=1 cargo test -p \
         low-view --features fixtures terminal"
    );
}

fn row_json(r: &Row) -> Value {
    let mut o = json!({
        "id": r.id,
        "label": r.label,
        "shows": r.shows.name(),
        "applies": r.applies.name(),
    });
    if let Some(k) = r.key() {
        o["key"] = json!(k);
    }
    if let Some(d) = r.detail {
        o["detail"] = json!(d);
    }
    if let Some(v) = r.default {
        o["default"] = v.json();
    }
    match r.control {
        Control::Number { unit, min, max } => {
            o["control"] = json!({"kind": "number", "unit": unit, "min": min, "max": max});
        }
        Control::Segmented(cs) | Control::Picker(cs) => {
            let cs: Vec<Value> = cs
                .iter()
                .map(|c| json!({"value": c.value.json(), "label": c.label}))
                .collect();
            o["control"] = json!({"kind": "choice", "choices": cs});
        }
        Control::Toggle { on, off } => {
            o["control"] = json!({"kind": "toggle", "on": on.json(), "off": off.json()});
        }
        Control::Names => o["control"] = json!({"kind": "names"}),
        Control::Text { placeholder } => {
            o["control"] = json!({"kind": "text", "placeholder": placeholder});
        }
        _ => o["control"] = json!({"kind": "other"}),
    }
    o
}

/// `tests/fixtures/ui/settings-terminal.json`: the navigation, every page's layout, the 33
/// rows only the terminal has, where every row shows and when it applies, and the
/// terminal's new words (plan-tui-settings 5.2).
#[test]
fn settings_terminal_json_is_the_terminal_s_table() {
    let nav: Vec<Value> = NAV
        .iter()
        .map(|p| {
            let groups: Vec<Value> = layout(*p)
                .iter()
                .map(|g| json!({"heading": g.heading, "slots": g.slots}))
                .collect();
            json!({"title": p.title(), "slug": p.slug(), "layout": groups})
        })
        .collect();
    let classes: serde_json::Map<String, Value> = settings::ROWS
        .iter()
        .chain(ROWS_TERMINAL)
        .map(|r| {
            (
                r.id.to_string(),
                json!({"shows": r.shows.name(), "applies": r.applies.name()}),
            )
        })
        .collect();
    let applies: serde_json::Map<String, Value> = Applies::ALL
        .iter()
        .map(|a| {
            (
                a.name().to_string(),
                json!({"words": a.words(), "saved": a.saved()}),
            )
        })
        .collect();
    let new: serde_json::Map<String, Value> = words::NEW
        .iter()
        .map(|(n, w)| (n.to_string(), json!(w)))
        .collect();
    let doc = json!({
        "about": "The terminal's settings area (plan-tui-settings 5.2): its navigation and each page's layout (a slot is a row id, or + and the page's own item), the rows only the terminal has, where every row shows and when a change of it applies, and the terminal's new words. Written by low_view's settings_terminal_json test (LOW_BLESS=1).",
        "nav": nav,
        "rows_terminal": ROWS_TERMINAL.iter().map(row_json).collect::<Vec<_>>(),
        "rows": classes,
        "applies": applies,
        "words": new,
    });
    let mut s = serde_json::to_string_pretty(&doc).unwrap();
    s.push('\n');
    check("settings-terminal.json", &s);
}

/// `tests/fixtures/ui/words.json`: the words both apps say, now in `low_view::words`, for
/// the Mac to check against later (plan-tui-settings 4.2).
#[test]
fn words_json_is_the_shared_words() {
    let words: serde_json::Map<String, Value> = words::SHARED
        .iter()
        .map(|(n, w)| (n.to_string(), json!(w)))
        .collect();
    let doc = json!({
        "about": "Words both apps say, each in its own code, now also in low_view::words (plan-tui-settings 4.2). A {name} is filled in. Written by low_view's words_json test (LOW_BLESS=1).",
        "words": words,
    });
    let mut s = serde_json::to_string_pretty(&doc).unwrap();
    s.push('\n');
    check("words.json", &s);
}

/// The text outlines of the terminal's pages, on the settings mockup's state
/// (`tests/fixtures/ui/tui/outline-<page>.txt`): the terminal's parity record.
#[cfg(feature = "fixtures")]
#[test]
fn the_outlines_of_general_and_context_are_the_pages() {
    use crate::fixtures::{Screen, screen};
    let m = screen(Screen::SettingsProviders).model;
    for page in [
        Page::Section(Section::General),
        Page::Section(Section::Context),
    ] {
        let t = state(page);
        let body = outline(&items(&m, &t, page));
        let text = format!(
            "# The terminal's Settings › {} (plan-tui-settings 3), on the settings mockup's \
             state (low_view::fixtures, Screen::SettingsProviders).\n# Format: \
             low_view::outline. Written by low_view's terminal outline test (LOW_BLESS=1).\n\n{body}",
            page.title()
        );
        check(&format!("tui/outline-{}.txt", page.slug()), &text);
        // The grammar of the apps' outlines.
        let lines = crate::outline::parse(&body).unwrap();
        assert!(lines.iter().all(|l| crate::outline::is_role(&l.role)));
    }
}
