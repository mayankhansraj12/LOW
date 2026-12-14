//! The terminal's settings pages with lists (plan-tui-settings 7.4, lane VIEW-B): Providers,
//! Permissions, MCP servers, Keybindings and Projects, as `low_view::app::terminal` makes
//! them, and what their keys become.

use low_types::{
    AccountInfo, McpCounts, McpKeySource, McpScope, McpServerInfo, McpState, McpTransport,
    PermissionMode, SignInState,
};
use low_view::app::chatgpt::SignInWait;
use low_view::app::mcp::McpOutcome;
use low_view::app::settings::{
    AccountRow, KeyChecked, KeyFrom, KeyRow, Layer, Layers, Loaded, Scope, Section, Server,
    SettingsAction, SettingsEffect, SettingsOutcome,
};
use low_view::app::terminal::{
    self, Ask, Confirm, Editor, Input, Item, Kind, Page, SessionFacts, Step, TerminalState,
};
use low_view::app::{ApiKey, AppAction, AppModel, Effect, Outcome, UiAction};
use low_view::keymap::{Action, Chord};
use serde_json::{Value, json};

/// Unix seconds of the tests' wall clock.
const NOW: i64 = 1_795_773_600;

fn loaded(config: Value, keys: Vec<KeyRow>, accounts: Vec<AccountRow>, layers: Layers) -> AppModel {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Clock {
        unix: NOW,
        utc_offset: 0,
    });
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
        Box::new(Loaded {
            config,
            keys,
            accounts,
            theme: "low-dark".into(),
            layers,
            ..Loaded::default()
        }),
    ))));
    m
}

/// The page as a Mac has it, on every system.
fn state(page: Page) -> TerminalState {
    TerminalState {
        page,
        os: low_view::app::settings::Os::Mac,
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

fn letters(item: &Item) -> String {
    item.acts.iter().map(|a| a.key).collect()
}

/// Send a step's actions to the reducer; the effects they raise.
fn run(m: &mut AppModel, step: Step) -> Vec<Effect> {
    match step {
        Step::Do(actions) => actions
            .into_iter()
            .flat_map(|a| m.apply(AppAction::Ui(a)))
            .collect(),
        other => panic!("not actions: {other:?}"),
    }
}

/// A confirmation's question and what `y` then does.
fn confirmed(step: Step) -> (String, Step) {
    match step {
        Step::Confirm(Confirm { question, then, .. }) => (question, *then),
        other => panic!("not a confirmation: {other:?}"),
    }
}

const PROVIDERS: Page = Page::Section(Section::Providers);
const PERMISSIONS: Page = Page::Section(Section::Permissions);
const MCP: Page = Page::Section(Section::Mcp);
const KEYS: Page = Page::Section(Section::Keybindings);
const PROJECTS: Page = Page::Section(Section::Projects);
const ENTER: char = '\n';

fn account(id: &str, state: SignInState, plan: bool) -> AccountRow {
    AccountRow {
        provider: id.into(),
        account: AccountInfo {
            state,
            label: Some("ada@example.com".into()),
            email: Some("ada@example.com".into()),
            plan_usage: plan,
        },
        stored: Some(KeyFrom::Keychain),
        search_refused: Vec::new(),
    }
}

fn key(provider: &str, from: KeyFrom, ok: Option<bool>) -> KeyRow {
    KeyRow {
        provider: provider.into(),
        from,
        checked: ok.map(|ok| KeyChecked {
            at_ms: (NOW - 3600) * 1000,
            ok,
            latency_ms: Some(420),
        }),
    }
}

/// A block's state line, its first fact and its letters.
fn block(items: &[Item], id: &str) -> (String, String, String) {
    let b = find(items, id);
    assert_eq!(b.kind, Kind::Block, "{id}");
    (
        b.value.clone(),
        b.lines.first().cloned().unwrap_or_default(),
        letters(b),
    )
}

// ---------------------------------------------------------------------------------------
// Providers
// ---------------------------------------------------------------------------------------

#[test]
fn each_provider_state_gives_its_state_line_and_letters() {
    let config = json!({
        "providers": {"lab": {"type": "openai-compatible", "base_url": "http://10.0.0.5:8000/v1"}},
    });
    let keys = vec![
        key("anthropic", KeyFrom::Keychain, Some(true)),
        key("openai", KeyFrom::Missing, None),
        key(
            "openrouter",
            KeyFrom::Env("OPENROUTER_API_KEY".into()),
            None,
        ),
        key("lab", KeyFrom::Missing, None),
    ];
    let accounts = vec![
        account("chatgpt", SignInState::SignedIn, true),
        account("chatgpt-work", SignInState::SignedIn, false),
        account("chatgpt-old", SignInState::Expired, false),
        account("chatgpt-gone", SignInState::SignedOut, false),
    ];
    let mut m = loaded(config, keys, accounts, Layers::default());
    m.settings.servers.insert(
        "ollama".into(),
        Server::Reachable {
            models: vec!["a".into(), "b".into(), "c".into(), "d".into()],
            address: None,
        },
    );
    m.settings.servers.insert(
        "lab".into(),
        Server::Unreachable("connection refused".into()),
    );
    let t = state(PROVIDERS);
    let items = terminal::items(&m, &t, PROVIDERS);

    assert_eq!(
        block(&items, "provider.chatgpt"),
        (
            "✓ Signed in as ada@example.com".into(),
            String::new(),
            "gwmx".into()
        )
    );
    assert_eq!(find(&items, "provider.chatgpt").label, "ChatGPT plan");
    let work = block(&items, "provider.chatgpt-work");
    assert_eq!(
        work.0,
        "! Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. Enable it, \
         or use an API key."
    );
    assert_eq!(work.2, format!("{ENTER}x"));
    assert_eq!(
        find(&items, "provider.chatgpt-work").acts[0].label,
        "Enable ChatGPT plan usage"
    );
    let old = block(&items, "provider.chatgpt-old");
    assert_eq!(
        old.0,
        "✗ Your ChatGPT sign-in has expired or was disconnected. Sign in again."
    );
    assert_eq!(old.2, format!("{ENTER}a"));
    let gone = block(&items, "provider.chatgpt-gone");
    assert_eq!(gone.0, "Not signed in");
    assert_eq!(gone.2, format!("{ENTER}a"));

    assert_eq!(
        block(&items, "provider.anthropic"),
        (
            "● Connected · tested today, 420 ms".into(),
            "Key in the keychain".into(),
            "tkmwux".into()
        )
    );
    assert_eq!(
        block(&items, "provider.openai"),
        (
            "○ No key".into(),
            "Add a key to use its models".into(),
            ENTER.to_string()
        )
    );
    assert_eq!(find(&items, "provider.openai").acts[0].label, "Add key");
    // OpenRouter goes through Chat Completions, which has no web search: no switch for it.
    assert_eq!(
        block(&items, "provider.openrouter"),
        (
            "○ Never tested".into(),
            "Key from OPENROUTER_API_KEY in your environment".into(),
            "tm".into()
        )
    );
    assert_eq!(
        find(&items, "provider.anthropic").acts[3].label,
        "Let Anthropic models search the web"
    );
    assert_eq!(
        block(&items, "provider.ollama"),
        (
            "● Running".into(),
            "127.0.0.1:11434 · 4 models".into(),
            "f".into()
        )
    );
    let lab = block(&items, "provider.lab");
    assert_eq!(lab.0, "✗ Not reachable");
    assert_eq!(lab.1, "http://10.0.0.5:8000/v1 · OpenAI-compatible");
    assert!(lab.2.contains('f') && lab.2.contains('x') && lab.2.starts_with(ENTER));

    // A key being tested, and one that failed.
    m.settings.key_tests.insert(
        "anthropic".into(),
        low_view::app::settings::KeyTest::Testing,
    );
    let items = terminal::items(&m, &t, PROVIDERS);
    assert_eq!(block(&items, "provider.anthropic").0, "◌ Testing…");
    m.settings.key_tests.insert(
        "anthropic".into(),
        low_view::app::settings::KeyTest::Failed("401 Unauthorized".into()),
    );
    let items = terminal::items(&m, &t, PROVIDERS);
    let a = find(&items, "provider.anthropic");
    assert_eq!(a.value, "✗ Not working · the test failed");
    assert!(a.lines.contains(&"401 Unauthorized".to_string()));
}

#[test]
fn the_plan_card_and_the_sign_in_show_the_address_in_full() {
    let mut m = loaded(json!({}), Vec::new(), Vec::new(), Layers::default());
    let mut t = state(PROVIDERS);
    let items = terminal::items(&m, &t, PROVIDERS);
    let card = find(&items, "provider.chatgpt");
    assert_eq!(card.label, "Use your ChatGPT plan");
    assert_eq!(card.value, "Not signed in");
    assert_eq!(card.acts[0].label, "Continue with ChatGPT");
    let step = terminal::input(&m, &mut t, card, Input::Enter);
    let fx = run(&mut m, step);
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::SignIn { provider, consent: false, fresh: false })]
            if provider == "chatgpt"
    ));

    let url = "http://127.0.0.1:53124/auth/start?state=0123456789abcdef0123456789abcdef";
    m.settings.sign_ins.insert(
        "chatgpt".into(),
        SignInWait {
            job: None,
            url: Some(url.into()),
            cancelling: false,
        },
    );
    let items = terminal::items(&m, &t, PROVIDERS);
    let b = find(&items, "provider.chatgpt");
    assert_eq!(b.value, "◌ Signing in");
    assert_eq!(
        b.lines,
        [
            "Finish signing in in your browser.",
            "If the page did not open, open this address on this computer:",
            url,
            "The sign-in waits ten minutes for the browser.",
        ]
    );
    assert_eq!(letters(b), "cox");
    assert_eq!(
        terminal::input(&m, &mut t, b, Input::Act('c')),
        Step::Ask(Ask::Copy(url.into()))
    );
    assert_eq!(
        terminal::input(&m, &mut t, b, Input::Act('o')),
        Step::settings(SettingsAction::OpenSignInAgain("chatgpt".into()))
    );
    assert_eq!(
        terminal::input(&m, &mut t, b, Input::Act('x')),
        Step::settings(SettingsAction::CancelSignIn("chatgpt".into()))
    );
    let d = terminal::detail(&m, &t, b);
    assert!(d.notes.iter().any(|n| n.contains("holds no token")));
}

#[test]
fn a_typed_key_never_appears_in_an_item() {
    const SECRET: &str = "sk-test-0123456789-do-not-show";
    let mut m = loaded(
        json!({"secrets": {"store": "file"}}),
        vec![key("openai", KeyFrom::Missing, None)],
        Vec::new(),
        Layers::default(),
    );
    let mut t = state(PROVIDERS);
    let items = terminal::items(&m, &t, PROVIDERS);
    let openai = find(&items, "provider.openai").clone();
    // The field's help names the store that will really be used.
    assert_eq!(
        terminal::input(&m, &mut t, &openai, Input::Enter),
        Step::Edit(Editor::Secret {
            help: "Stored in credentials.toml, readable only by you. Never written to \
                   config.toml."
                .into()
        })
    );
    assert!(
        find(&items, "+intro")
            .label
            .contains("credentials.toml, readable only by you")
    );
    let step = terminal::input(&m, &mut t, &openai, Input::Secret(ApiKey::new(SECRET)));
    assert!(!format!("{step:?}").contains(SECRET));
    let fx = run(&mut m, step);
    match fx.as_slice() {
        [Effect::Settings(SettingsEffect::SaveKey { provider, key })] => {
            assert_eq!(provider, "openai");
            assert_eq!(key.expose(), SECRET);
        }
        other => panic!("{other:?}"),
    }
    // While it is saved, and after, nothing on any page holds it.
    for page in terminal::NAV.iter().copied().filter(|p| !p.is_screen()) {
        let t = state(page);
        for item in terminal::items(&m, &t, page) {
            let all = format!("{item:?} {:?}", terminal::detail(&m, &t, &item));
            assert!(!all.contains(SECRET), "{page:?} shows the key: {all}");
        }
    }
    // The tile's key field: the same, for the provider the tile named.
    let add = find(&terminal::items(&m, &t, PROVIDERS), "+add-provider").clone();
    assert_eq!(letters(&add), "caorvs");
    for (letter, provider) in [('a', "anthropic"), ('v', "venice")] {
        assert!(matches!(
            terminal::input(&m, &mut t, &add, Input::Act(letter)),
            Step::Edit(Editor::Secret { .. })
        ));
        let step = terminal::input(&m, &mut t, &add, Input::Secret(ApiKey::new(SECRET)));
        assert!(
            matches!(&step, Step::Do(a) if a[0] == UiAction::Settings(SettingsAction::EditKey(provider.into()))),
            "{letter}: {step:?}"
        );
    }
    // The last tile is still the server form.
    assert!(matches!(
        terminal::input(&m, &mut t, &add, Input::Act('s')),
        Step::Edit(Editor::Form(_))
    ));
}

#[test]
fn removing_a_key_a_server_and_the_store_change_ask_first() {
    let mut m = loaded(
        json!({"providers": {"lab": {"type": "openai-compatible", "base_url": "http://x:1/v1"}}}),
        vec![key("anthropic", KeyFrom::Keychain, Some(true))],
        vec![account("chatgpt", SignInState::SignedIn, true)],
        Layers::default(),
    );
    let mut t = state(PROVIDERS);
    let items = terminal::items(&m, &t, PROVIDERS);
    let (q, then) = confirmed(terminal::input(
        &m,
        &mut t,
        find(&items, "provider.anthropic"),
        Input::Act('x'),
    ));
    assert_eq!(q, "Remove the Anthropic key?");
    assert_eq!(
        then,
        Step::settings(SettingsAction::RemoveKey("anthropic".into()))
    );
    let (q, _) = confirmed(terminal::input(
        &m,
        &mut t,
        find(&items, "provider.lab"),
        Input::Act('x'),
    ));
    assert_eq!(q, "Remove lab?");
    let (q, then) = confirmed(terminal::input(
        &m,
        &mut t,
        find(&items, "provider.chatgpt"),
        Input::Act('x'),
    ));
    assert_eq!(q, "Sign out of ChatGPT?");
    assert_eq!(
        then,
        Step::settings(SettingsAction::SignOut("chatgpt".into()))
    );
    // Web search per provider: Anthropic's is on until turned off, the plan's off.
    assert_eq!(
        terminal::input(
            &m,
            &mut t,
            find(&items, "provider.anthropic"),
            Input::Act('w')
        ),
        Step::settings(SettingsAction::PlanSearch {
            provider: "anthropic".into(),
            on: false
        })
    );
    assert_eq!(
        terminal::input(
            &m,
            &mut t,
            find(&items, "provider.chatgpt"),
            Input::Act('w')
        ),
        Step::settings(SettingsAction::PlanSearch {
            provider: "chatgpt".into(),
            on: true
        })
    );
    // Keep keys in: a private file, after asking.
    let store = find(&items, "secrets.store");
    assert_eq!(store.value, "The system keychain");
    let (q, then) = confirmed(terminal::input(&m, &mut t, store, Input::Pick(1)));
    assert_eq!(q, "Keep keys in a private file?");
    let fx = run(&mut m, then);
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::Set { key, .. })] if key == "secrets.store"
    ));
    // LOW_KEYCHAIN=off decides it for this run.
    t.env.insert("LOW_KEYCHAIN".into(), "off".into());
    let items = terminal::items(&m, &t, PROVIDERS);
    let store = find(&items, "secrets.store");
    assert_eq!(store.tag.as_deref(), Some("LOW_KEYCHAIN"));
    assert!(store.disabled.is_some());
}

#[test]
fn models_open_under_their_block_and_space_hides_one() {
    let mut m = loaded(
        json!({"providers": {"anthropic": {"type": "anthropic", "hide": ["claude-old"]}}}),
        vec![key("anthropic", KeyFrom::Keychain, Some(true))],
        Vec::new(),
        Layers::default(),
    );
    m.settings
        .cloud_models
        .insert("anthropic".into(), vec!["claude-opus-5-5".into()]);
    let mut t = state(PROVIDERS);
    let items = terminal::items(&m, &t, PROVIDERS);
    let b = find(&items, "provider.anthropic").clone();
    assert_eq!(
        terminal::input(&m, &mut t, &b, Input::Act('m')),
        Step::Nothing
    );
    let items = terminal::items(&m, &t, PROVIDERS);
    let shown = find(&items, "provider.anthropic#model#claude-opus-5-5");
    assert_eq!(shown.kind, Kind::Toggle(true));
    let hidden = find(&items, "provider.anthropic#model#claude-old");
    assert_eq!(hidden.kind, Kind::Toggle(false));
    assert_eq!(
        terminal::input(&m, &mut t, shown, Input::Space),
        Step::Do(vec![UiAction::Settings(SettingsAction::HideModel {
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            hidden: true
        })])
    );
}

#[test]
fn a_server_s_form_checks_its_address_then_saves() {
    let m = loaded(json!({}), Vec::new(), Vec::new(), Layers::default());
    let mut t = state(PROVIDERS);
    let add = find(&terminal::items(&m, &t, PROVIDERS), "+add-provider").clone();
    match terminal::input(&m, &mut t, &add, Input::Act('s')) {
        Step::Edit(Editor::Form(fields)) => {
            let labels: Vec<&str> = fields.iter().map(|f| f.label.as_str()).collect();
            assert_eq!(labels, ["Name", "Address", "API key (optional)"]);
            assert!(fields[2].secret);
        }
        other => panic!("{other:?}"),
    }
    let form = |name: &str, address: &str| Input::Form {
        fields: vec![name.into(), address.into()],
        secret: None,
    };
    assert_eq!(
        terminal::input(&m, &mut t, &add, form("lab", "10.0.0.5:8000")),
        Step::Say("Type the server's address, starting with http:// or https://.".into())
    );
    assert_eq!(
        terminal::input(&m, &mut t, &add, form("", "http://x")),
        Step::Say("Type a name.".into())
    );
    let step = terminal::input(&m, &mut t, &add, form("lab", "http://10.0.0.5:8000/v1"));
    assert!(
        matches!(&step, Step::Do(a) if a.last() == Some(&UiAction::Settings(SettingsAction::SaveServer)))
    );
}

// ---------------------------------------------------------------------------------------
// Permissions
// ---------------------------------------------------------------------------------------

fn project_layers() -> Layers {
    Layers {
        folder: Some("/work/api".into()),
        project: vec![
            Layer {
                scope: Scope::Project,
                file: "/work/api/.low/settings.toml".into(),
                values: json!({"permissions": {"allow": ["edit(src/**)"]}}),
                trusted: true,
                error: None,
            },
            Layer {
                scope: Scope::ProjectLocal,
                file: "/work/api/.low/settings.local.toml".into(),
                values: json!({"permissions": {"allow": ["bash(make*)"]}}),
                trusted: true,
                error: None,
            },
        ],
        ..Layers::default()
    }
}

#[test]
fn a_rule_the_engine_refuses_stays_in_the_field_with_its_message() {
    let mut m = loaded(
        json!({"permissions": {"allow": ["read"], "ask": [], "deny": []}}),
        Vec::new(),
        Vec::new(),
        Layers::default(),
    );
    let mut t = state(PERMISSIONS);
    let items = terminal::items(&m, &t, PERMISSIONS);
    let add = find(&items, "permissions.allow#+").clone();
    assert_eq!(add.label, "Add a rule…");
    assert_eq!(
        terminal::input(&m, &mut t, &add, Input::Enter),
        Step::Edit(Editor::Text {
            placeholder: "bash(cargo test*)".into(),
            text: String::new()
        })
    );
    let step = terminal::input(&m, &mut t, &add, Input::Text("bash(cargo".into()));
    let fx = run(&mut m, step);
    assert_eq!(
        fx,
        [Effect::Settings(SettingsEffect::CheckRule {
            list: "permissions.allow".into(),
            rule: "bash(cargo".into()
        })]
    );
    m.apply(AppAction::Done(Outcome::Settings(
        SettingsOutcome::RuleChecked {
            list: "permissions.allow".into(),
            rule: "bash(cargo".into(),
            result: Err("expected ) after the pattern".into()),
        },
    )));
    let items = terminal::items(&m, &t, PERMISSIONS);
    let add = find(&items, "permissions.allow#+");
    assert_eq!(add.value, "bash(cargo");
    assert_eq!(add.lines, ["expected ) after the pattern"]);
    assert!(add.marks.failed);
    // Enter opens the field again on the text.
    assert_eq!(
        terminal::input(&m, &mut t, add, Input::Enter),
        Step::Edit(Editor::Text {
            placeholder: "bash(cargo test*)".into(),
            text: "bash(cargo".into()
        })
    );
    // One that reads is added.
    let step = terminal::input(&m, &mut t, add, Input::Text("bash(cargo test*)".into()));
    run(&mut m, step);
    let fx = m.apply(AppAction::Done(Outcome::Settings(
        SettingsOutcome::RuleChecked {
            list: "permissions.allow".into(),
            rule: "bash(cargo test*)".into(),
            result: Ok(()),
        },
    )));
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::Set { key, value })]
            if key == "permissions.allow" && *value == json!(["read", "bash(cargo test*)"])
    ));
    let items = terminal::items(&m, &t, PERMISSIONS);
    assert!(find(&items, "permissions.allow#+").lines.is_empty());
}

#[test]
fn a_project_s_rule_is_read_only_in_your_scope_and_removable_in_its_own() {
    let mut m = loaded(
        json!({"permissions": {"allow": ["read"]}}),
        Vec::new(),
        Vec::new(),
        project_layers(),
    );
    let mut t = state(PERMISSIONS);
    let items = terminal::items(&m, &t, PERMISSIONS);
    // Your settings: every rule, the project's tagged and read-only.
    assert_eq!(find(&items, "permissions.allow").value, "3");
    let mine = find(&items, "permissions.allow#read");
    assert!(mine.disabled.is_none() && mine.tag.is_none());
    let shared = find(&items, "permissions.allow#project#edit(src/**)");
    assert_eq!(shared.tag.as_deref(), Some("this project"));
    assert!(matches!(
        terminal::input(&m, &mut t, shared, Input::Act('x')),
        Step::Say(_)
    ));
    assert_eq!(
        terminal::input(&m, &mut t, shared, Input::Act('e')),
        Step::Ask(Ask::Edit {
            file: "/work/api/.low/settings.toml".into(),
            key: Some("permissions.allow".into())
        })
    );
    let local = find(&items, "permissions.allow#local#bash(make*)");
    assert_eq!(local.tag.as_deref(), Some("this project, only you"));
    assert!(local.disabled.is_some());
    let d = terminal::detail(&m, &t, local);
    assert!(
        d.facts
            .iter()
            .any(|(n, v)| n == "Set by" && v == "this project, only you")
    );
    // Yours is removable here.
    assert_eq!(
        terminal::input(&m, &mut t, mine, Input::Act('x')),
        Step::settings(SettingsAction::Set {
            key: "permissions.allow".into(),
            value: json!([])
        })
    );

    // This project, only you: its own rules alone, removable.
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Scope(
        Scope::ProjectLocal,
    ))));
    let items = terminal::items(&m, &t, PERMISSIONS);
    assert!(!ids(&items).iter().any(|i| i.contains("edit(src")));
    let own = find(&items, "permissions.allow#bash(make*)");
    assert!(own.disabled.is_none() && own.tag.is_none());
    let step = terminal::input(&m, &mut t, own, Input::Act('x'));
    assert_eq!(
        step,
        Step::settings(SettingsAction::Set {
            key: "permissions.allow".into(),
            value: Value::Null
        })
    );
    let fx = run(&mut m, step);
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::UnsetIn { scope: Scope::ProjectLocal, key })]
            if key == "permissions.allow"
    ));
}

#[test]
fn this_session_s_mode_and_allow_everything() {
    let m = loaded(json!({}), Vec::new(), Vec::new(), Layers::default());
    let mut t = state(PERMISSIONS);
    let items = terminal::items(&m, &t, PERMISSIONS);
    assert_eq!(
        find(&items, "+session-mode").label,
        "No session is open here."
    );
    t.session = Some(SessionFacts {
        id: Some(low_types::SessionId("s1".into())),
        title: "Fix".into(),
        model: "local/x".into(),
        mode: PermissionMode::Ask,
    });
    t.acks = Some(2);
    let items = terminal::items(&m, &t, PERMISSIONS);
    let mode = find(&items, "+session-mode");
    assert_eq!(mode.value, "Ask · Shift+Tab or /mode changes it.");
    assert_eq!(
        terminal::input(&m, &mut t, mode, Input::Pick(0)),
        Step::Ask(Ask::Op(low_types::Op::SetMode {
            mode: PermissionMode::Plan
        }))
    );
    assert!(matches!(
        terminal::input(&m, &mut t, mode, Input::Pick(3)),
        Step::Do(a) if matches!(a[0], UiAction::Permissions(_))
    ));
    let allow = find(&items, "+allow-everything");
    assert_eq!(allow.label, "Confirmed in 2 projects");
    assert_eq!(allow.value, "Forget confirmations");
    let (q, _) = confirmed(terminal::input(&m, &mut t, allow, Input::Enter));
    assert_eq!(q, "Forget the confirmations?");
    t.acks = Some(0);
    let items = terminal::items(&m, &t, PERMISSIONS);
    assert_eq!(
        find(&items, "+allow-everything").disabled.as_deref(),
        Some("No project is confirmed.")
    );
}

// ---------------------------------------------------------------------------------------
// MCP servers
// ---------------------------------------------------------------------------------------

fn server(name: &str, state: McpState, scope: McpScope) -> McpServerInfo {
    McpServerInfo {
        name: name.into(),
        scope,
        transport: McpTransport::Stdio,
        target: "npx -y @modelcontextprotocol/server-filesystem .".into(),
        enabled: state != McpState::Disabled,
        state,
        protocol: None,
        server: None,
        key: McpKeySource::None,
        listed: None,
        tools_total: 12,
        offered: McpCounts { full: 12, lean: 8 },
        spec_tokens: McpCounts {
            full: 1900,
            lean: 900,
        },
        tools: Vec::new(),
        error: None,
        log: vec!["started".into()],
    }
}

#[test]
fn mcp_servers_are_blocks_with_their_letters() {
    let mut m = loaded(json!({}), Vec::new(), Vec::new(), Layers::default());
    let mut t = state(MCP);
    m.apply(AppAction::Done(Outcome::Mcp(McpOutcome::Listed(Ok(
        Vec::new(),
    )))));
    let items = terminal::items(&m, &t, MCP);
    assert_eq!(
        find(&items, "+empty").label,
        "No MCP servers yet. Add one to config.toml, for example:"
    );
    let example = find(&items, "+example");
    assert!(matches!(
        terminal::input(&m, &mut t, example, Input::Act('c')),
        Step::Ask(Ask::Copy(_))
    ));

    m.apply(AppAction::Done(Outcome::Mcp(McpOutcome::Listed(Ok(vec![
        server("files", McpState::Listed, McpScope::User),
        server("tracker", McpState::NeedsTrust, McpScope::Project),
        server("docs", McpState::Disabled, McpScope::User),
    ])))));
    let items = terminal::items(&m, &t, MCP);
    let files = find(&items, "mcp.files");
    assert_eq!(files.value, "● Ready");
    assert_eq!(
        files.lines,
        [
            "yours · stdio",
            "npx -y @modelcontextprotocol/server-filesystem .",
            "12 tools · 8 offered to local models · about 1.9K tokens in every prompt",
        ]
    );
    assert_eq!(letters(files), " ftkl");
    assert_eq!(files.acts[2].label, "Tools (12)");
    assert_eq!(find(&items, "mcp.docs").value, "– Off");
    assert_eq!(
        terminal::input(&m, &mut t, files, Input::Space),
        Step::Do(vec![UiAction::Mcp(
            low_view::app::mcp::McpAction::SetEnabled {
                server: "files".into(),
                on: false
            }
        )])
    );
    let tracker = find(&items, "mcp.tracker");
    assert_eq!(
        terminal::input(&m, &mut t, tracker, Input::Space),
        Step::Say("Trust the project first.".into())
    );
    assert_eq!(
        terminal::input(&m, &mut t, find(&items, "mcp.docs"), Input::Act('f')),
        Step::Say("Turn it on, or trust the project, first".into())
    );
    assert!(matches!(
        terminal::input(&m, &mut t, files, Input::Act('k')),
        Step::Edit(Editor::Secret { help }) if help.starts_with("Key for files.")
    ));
    assert_eq!(
        terminal::input(&m, &mut t, files, Input::Act('e')),
        Step::Ask(Ask::Edit {
            file: String::new(),
            key: Some("mcp.servers.files".into())
        })
    );
    // The log opens under the block.
    let step = terminal::input(&m, &mut t, files, Input::Act('l'));
    run(&mut m, step);
    let items = terminal::items(&m, &t, MCP);
    assert_eq!(find(&items, "mcp.files#log#0").label, "started");
    assert_eq!(find(&items, "mcp.files").acts[4].label, "Hide log");
    assert_eq!(
        find(&items, "mcp.max_tools_lean").label,
        "Most tools offered to local models"
    );
}

// ---------------------------------------------------------------------------------------
// Keybindings
// ---------------------------------------------------------------------------------------

#[test]
fn a_conflict_then_replace_gives_the_reducer_s_two_set_keys() {
    let mut m = loaded(json!({}), Vec::new(), Vec::new(), Layers::default());
    let mut t = state(KEYS);
    let items = terminal::items(&m, &t, KEYS);
    // This terminal: the nine actions, in their groups.
    let shown: Vec<&str> = items
        .iter()
        .filter(|i| i.kind == Kind::Shortcut)
        .map(|i| i.label.as_str())
        .collect();
    assert_eq!(shown.len(), 9);
    assert!(shown.contains(&"Settings") && shown.contains(&"Stop the turn"));
    let last = find(&items, "key.tool.toggle_last").clone();
    assert_eq!(last.value, "Ctrl+O");
    assert_eq!(
        terminal::input(&m, &mut t, &last, Input::Enter),
        Step::Edit(Editor::Chord)
    );
    let ctrl_t = Chord::parse("ctrl+t").unwrap();
    let step = terminal::input(&m, &mut t, &last, Input::Chord(Some(ctrl_t)));
    assert!(run(&mut m, step).is_empty());
    let items = terminal::items(&m, &t, KEYS);
    let last = find(&items, "key.tool.toggle_last").clone();
    assert_eq!(last.value, "Ctrl+T");
    assert_eq!(last.lines, ["Used by Show or hide reasoning"]);
    assert_eq!(last.acts[0].label, "Replace");
    // Esc leaves both as they were: the reducer drops the conflict, nothing is written.
    assert_eq!(
        terminal::input(&m, &mut t, &last, Input::Cancel),
        Step::settings(SettingsAction::CancelConflict)
    );
    let step = terminal::input(&m, &mut t, &last, Input::Enter);
    assert_eq!(step, Step::settings(SettingsAction::ReplaceShortcut));
    let fx = run(&mut m, step);
    let names: Vec<&str> = fx
        .iter()
        .map(|e| match e {
            Effect::Settings(SettingsEffect::SetKeys { action, .. }) => action.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["reasoning.toggle", "tool.toggle_last"]);
    let items = terminal::items(&m, &t, KEYS);
    assert!(find(&items, "key.tool.toggle_last").marks.changed);
    assert_eq!(find(&items, "key.reasoning.toggle").value, "");

    // A typed chord, checked; `r` resets one; Reset all asks.
    let last = find(&items, "key.tool.toggle_last").clone();
    assert_eq!(
        terminal::input(&m, &mut t, &last, Input::Text("ctrl+".into())),
        Step::Say("That is not a chord. Write the modifiers and a key: ctrl+shift+p.".into())
    );
    assert_eq!(
        terminal::input(&m, &mut t, &last, Input::Reset),
        Step::settings(SettingsAction::ResetShortcut(Action::ToggleLastTool))
    );
    let (q, then) = confirmed(terminal::input(
        &m,
        &mut t,
        find(&items, "+reset-all"),
        Input::Enter,
    ));
    assert_eq!(q, "Reset all shortcuts?");
    let fx = run(&mut m, then);
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::Unset(k))] if k == "keys"
    ));
}

#[test]
fn show_all_lists_every_action_and_the_notes_apply() {
    let m = loaded(json!({}), Vec::new(), Vec::new(), Layers::default());
    let mut t = state(KEYS);
    let show = find(&terminal::items(&m, &t, KEYS), "+show").clone();
    assert_eq!(show.value, "This terminal");
    terminal::input(&m, &mut t, &show, Input::Pick(1));
    let items = terminal::items(&m, &t, KEYS);
    assert_eq!(find(&items, "+show").value, "All");
    let n = items
        .iter()
        .filter(|i| matches!(i.kind, Kind::Shortcut | Kind::Fact) && i.id.starts_with("key."))
        .count();
    assert_eq!(n, Action::ALL.len());
    assert!(
        find(&items, "keys.Composer#note")
            .label
            .starts_with("Enter sends")
    );
    let family = find(&items, "key.session.goto_n");
    assert_eq!(family.kind, Kind::Fact);
    assert!(family.value.contains(" … "));
    let shortcuts = find(&items, "key.app.shortcuts");
    let d = terminal::detail(&m, &state(KEYS), shortcuts);
    // Cmd+/ on a Mac, Ctrl+/ elsewhere: each has its note.
    let note = if m.keymap.platform() == low_view::keymap::Platform::Mac {
        "A terminal never sends Command, so this key works in the app only."
    } else {
        "Many terminals do not send this chord."
    };
    assert!(d.notes.iter().any(|n| n == note), "{:?}", d.notes);
}

// ---------------------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------------------

fn project(id: &str, name: &str, trusted: bool, missing: bool) -> low_types::Project {
    low_types::Project {
        id: low_types::ProjectId(id.into()),
        path: format!("/work/{name}").into(),
        name: name.into(),
        last_opened: 0,
        pinned: false,
        trusted,
        trust_pending: !trusted,
        missing,
        scratch: false,
        broad: None,
    }
}

#[test]
fn projects_are_blocks_with_letters_and_two_confirmations() {
    let mut m = loaded(json!({}), Vec::new(), Vec::new(), Layers::default());
    m.apply(AppAction::Done(Outcome::Projects(vec![
        project("a1", "api-server", true, false),
        project("s2", "site", false, false),
        project("o3", "old", true, true),
    ])));
    let mut t = state(PROJECTS);
    t.cwd = Some("/work/api-server".into());
    let items = terminal::items(&m, &t, PROJECTS);
    let api = find(&items, "project.a1");
    assert_eq!(api.value, "Trusted");
    assert_eq!(api.lines, ["/work/api-server · this folder"]);
    let site = find(&items, "project.s2").clone();
    assert_eq!(site.value, "");
    assert_eq!(site.lines, ["/work/site · Not decided yet"]);
    assert_eq!(letters(&site), "tpnocx");
    let old = find(&items, "project.o3");
    assert_eq!(old.label, "! old");
    assert_eq!(letters(old), "tpnoclx");
    assert_eq!(old.lines, ["/work/old · the folder is missing"]);

    let (q, then) = confirmed(terminal::input(&m, &mut t, &site, Input::Act('t')));
    assert_eq!(q, "Trust site?");
    let fx = run(&mut m, then);
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::UpdateProject { flags, .. })] if flags.trusted == Some(true)
    ));
    let (q, then) = confirmed(terminal::input(&m, &mut t, &site, Input::Act('x')));
    assert_eq!(q, "Remove site from LOW?");
    let fx = run(&mut m, then);
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::RemoveProject(_))]
    ));
    // Turning trust off is at once; Rename and Locate are fields.
    let api = find(&items, "project.a1").clone();
    assert_eq!(
        terminal::input(&m, &mut t, &api, Input::Act('t')),
        Step::settings(SettingsAction::Trusted(
            low_types::ProjectId("a1".into()),
            false
        ))
    );
    assert!(matches!(
        terminal::input(&m, &mut t, &api, Input::Act('n')),
        Step::Edit(Editor::Text { .. })
    ));
    let step = terminal::input(&m, &mut t, &api, Input::Text("api".into()));
    let fx = run(&mut m, step);
    assert!(matches!(
        fx.as_slice(),
        [Effect::Settings(SettingsEffect::UpdateProject { flags, .. })]
            if flags.name.as_deref() == Some("api")
    ));
    let old = find(&items, "project.o3").clone();
    assert!(matches!(
        terminal::input(&m, &mut t, &old, Input::Act('l')),
        Step::Edit(Editor::Path { folder: true, .. })
    ));
    let here = std::env::temp_dir().display().to_string();
    assert!(matches!(
        terminal::input(&m, &mut t, &old, Input::Text(here)),
        Step::Do(a) if matches!(a[0], UiAction::RelocateProject { .. })
    ));
}

// ---------------------------------------------------------------------------------------
// The outlines
// ---------------------------------------------------------------------------------------

/// The outline of a page with each item's letters under it as buttons (Enter's own first):
/// the elements the apps draw as buttons on a block.
fn outline(items: &[Item]) -> String {
    // `terminal::outline` nests the letters itself now.
    terminal::outline(items)
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/ui/{name}"))
}

fn check(name: &str, want: &str) {
    let path = fixture(name);
    if std::env::var_os("LOW_BLESS").is_some() {
        std::fs::write(&path, want).unwrap();
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == want,
        "{name} is not what low_view::app::terminal says; run LOW_BLESS=1 cargo test -p \
         low-view --features fixtures terminal_b"
    );
}

#[cfg(feature = "fixtures")]
#[test]
fn the_outlines_of_the_pages_with_lists_are_the_pages() {
    use low_view::fixtures::{Screen, screen};
    let m = screen(Screen::SettingsProviders).model;
    for page in [PROVIDERS, PERMISSIONS, MCP, KEYS, PROJECTS] {
        let body = outline(&terminal::items(&m, &state(page), page));
        let text = format!(
            "# The terminal's Settings › {} (plan-tui-settings 3), on the settings mockup's \
             state (low_view::fixtures, Screen::SettingsProviders).\n# Format: \
             low_view::outline, with each item's letters under it as buttons. Written by \
             low_view's terminal_b outline test (LOW_BLESS=1).\n\n{body}",
            page.title()
        );
        check(&format!("tui/outline-{}.txt", page.slug()), &text);
        let lines = low_view::outline::parse(&body).unwrap();
        assert!(lines.iter().all(|l| low_view::outline::is_role(&l.role)));
    }
}

/// Every element of the apps' Providers outline that is not a pointer-only control is on
/// the terminal's page: the navigation is the terminal's own, the page's title is its
/// breadcrumb, "Open config.toml" is `e`, an "About …" button is `i`, and a radio group's
/// radios are the choices of the terminal's row of the same name.
#[cfg(feature = "fixtures")]
#[test]
fn the_providers_page_has_every_element_of_the_apps_outline() {
    use low_view::fixtures::{Screen, screen};
    let m = screen(Screen::SettingsProviders).model;
    let body = outline(&terminal::items(&m, &state(PROVIDERS), PROVIDERS));
    let name = |line: &str| {
        let line = line.trim_start();
        let line = line.strip_prefix("[egui] ").unwrap_or(line);
        let (_, name) = line.split_once(' ').unwrap_or(("", line));
        name.trim_end_matches('…').to_string()
    };
    let ours: Vec<String> = body.lines().map(name).collect();
    let apps = std::fs::read_to_string(fixture("outline-settings-providers.txt")).unwrap();
    let section = apps.split("# Providers").nth(1).unwrap();
    for line in section
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let n = name(line);
        if n == "Providers"
            || n == "Open config.toml"
            || n.starts_with("About ")
            || line.trim_start().starts_with("radio ")
        {
            continue;
        }
        assert!(
            ours.contains(&n),
            "the terminal's Providers has no {line:?}:\n{body}"
        );
    }
}
