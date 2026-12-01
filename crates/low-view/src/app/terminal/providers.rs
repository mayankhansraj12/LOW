//! Settings › Providers (plan-tui-settings 3.3): one block a provider, in
//! `Settings::providers`' order, with its state on the first line, its facts under it and
//! its letters; "+ Add a provider…" and its five tiles; Defaults; where keys are kept.
//!
//! A key is never a value. It is typed into the screen's secret field, comes back as
//! [`Input::Secret`] and goes to the reducer in the same step that saves it, so no item,
//! detail, status line or log ever holds it; the field's help names the store that will
//! really be used (`[secrets] store`, or `LOW_KEYCHAIN=off` for this run).
//!
//! A block's value is its state line with its glyph ("● Connected · tested today, 420 ms");
//! its `lines` are its facts and what is going on (the sign-in's address, a test's reason).
//! An act with the key [`ENTER`] is what Enter does on the block; a block without one opens
//! a popup of its letters. The helpers at the end are shared by the lane's other pages
//! (MCP servers, Projects).

use super::rows::{self, confirm};
use super::{
    Act, Ask, Detail, Does, Editor, Field, Input, Item, Kind, Page, Source, Step, TerminalState,
    layout,
};
use crate::app::action::{ApiKey, UiAction};
use crate::app::chatgpt::{self, CHATGPT};
use crate::app::model::AppModel;
use crate::app::settings::{
    self, KeyFrom, KeyTest, ProviderRow, Section, Server, Settings, SettingsAction as A,
};
use crate::app::usage::UsageAction;
use crate::words;
use low_types::{SignInState, UsageRange};
use serde_json::Value;

/// The act that is Enter's on a block: drawn as "Enter" in the hints and the inspector.
pub(crate) const ENTER: char = '\n';

// Words of this page that `low_view::words` does not have yet (plan-tui-settings 4.4).
pub(crate) const SIGN_OUT_QUESTION: &str = "Sign out of ChatGPT?";
pub(crate) const SIGN_OUT_DETAIL: &str =
    "LOW asks OpenAI to end the sign-in, then forgets it on this computer.";
pub(crate) const NO_MODELS_LISTED: &str = "No models listed yet";
pub(crate) const TEST_TO_LIST: &str = "Test the key to list them";
pub(crate) const KEY_NEVER_SHOWN: &str =
    "Tests run only when you ask. The key itself is never shown.";
pub(crate) const ADDRESS_HOLDS_NO_TOKEN: &str =
    "The address is a page on this computer that forwards to OpenAI. It holds no token.";
pub(crate) const KEYCHAIN_OFF: &str =
    "LOW_KEYCHAIN=off is set: keys go to credentials.toml for this run.";
pub(crate) const NO_MODELS_YET: &str = "No models yet";
pub(crate) const SET_UP_FIRST: &str = "Set up a model first";
pub(crate) const NOT_WORKING: &str = "Not working · the test failed";
pub(crate) const OPENAI_COMPATIBLE: &str = "OpenAI-compatible";
pub(crate) const SAVING: &str = "Saving…";

/// The glyphs of a state (2.12: never colour alone). `LOW_ASCII` is the renderer's.
pub(crate) const GOOD: &str = "●";
pub(crate) const UNKNOWN: &str = "○";
pub(crate) const BAD: &str = "✗";
pub(crate) const BUSY: &str = "◌";
pub(crate) const WARN: &str = "!";
pub(crate) const DONE: &str = "✓";

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let groups = layout(Page::Section(Section::Providers));
    rows::page(m, t, groups, |slot| own(m, t, slot))
}

/// Keys go to credentials.toml: `[secrets] store = "file"`, or the keychain is off for
/// this run.
pub(crate) fn file_store(m: &AppModel, t: &TerminalState) -> bool {
    m.settings.str("secrets.store") == Some("file")
        || t.env.get("LOW_KEYCHAIN").is_some_and(|v| v == "off")
}

fn own(m: &AppModel, t: &TerminalState, slot: &str) -> Option<Vec<Item>> {
    let s = &m.settings;
    match slot {
        "+intro" => Some(vec![text(
            slot,
            settings::providers_intro(file_store(m, t)),
        )]),
        "+providers" => Some(providers(m, t)),
        "+add-provider" => {
            let mut lines = Vec::new();
            if let Some(e) = s.server_draft.as_ref().filter(|d| d.new) {
                if e.saving {
                    lines.push(SAVING.to_string());
                }
                lines.extend(e.error.clone());
            }
            if let Some(d) = &s.account_draft {
                if d.saving {
                    lines.push(SAVING.to_string());
                }
                lines.extend(d.error.clone());
            }
            Some(vec![Item {
                id: slot.into(),
                kind: Kind::AddEntry,
                label: format!("{}…", words::ADD_PROVIDER),
                lines,
                acts: TILES
                    .iter()
                    .map(|(key, tile)| Act::new(*key, *tile, Does::Run))
                    .collect(),
                ..Item::default()
            }])
        }
        "default_model" => Some(default_model(m)),
        "secrets.store" => {
            let row = super::row(slot)?;
            let mut items = rows::row_items(m, t, row);
            if t.env.get("LOW_KEYCHAIN").is_some_and(|v| v == "off")
                && let Some(item) = items.first_mut()
            {
                item.tag = Some("LOW_KEYCHAIN".into());
                item.marks.source = Source::Env("LOW_KEYCHAIN".into());
                item.disabled = Some(KEYCHAIN_OFF.into());
            }
            Some(items)
        }
        "+saved-in-place" => Some(vec![text(slot, settings::SAVED_IN_PLACE)]),
        _ => None,
    }
}

pub(crate) fn text(id: &str, words: &str) -> Item {
    Item {
        id: id.into(),
        kind: Kind::Text,
        label: words.into(),
        ..Item::default()
    }
}

// ---------------------------------------------------------------------------------------
// The blocks
// ---------------------------------------------------------------------------------------

/// The blocks, with each one's Models list under it when it is open.
fn providers(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let s = &m.settings;
    let mut out = Vec::new();
    if s.plan_card() {
        out.push(plan_card(s));
    }
    for row in s.providers() {
        let item = block(m, &row);
        let open = t.open.contains(&format!("{}#models", item.id));
        let id = row.id().to_string();
        out.push(item);
        if open {
            out.extend(model_items(m, &id));
        }
    }
    out
}

fn block_id(provider: &str) -> String {
    format!("provider.{provider}")
}

/// "Use your ChatGPT plan": the built-in slot, never signed in to.
fn plan_card(s: &Settings) -> Item {
    let mut item = Item {
        id: block_id(CHATGPT),
        kind: Kind::Block,
        label: chatgpt::CARD_TITLE.into(),
        value: chatgpt::NOT_SIGNED_IN.into(),
        ..Item::default()
    };
    if let Some(w) = s.sign_ins.get(CHATGPT) {
        item.label = words::TILE_CHATGPT.into();
        signing_in(&mut item, w);
        return item;
    }
    note(s, CHATGPT, &mut item.lines);
    if s.can_register_again(CHATGPT) {
        item.acts
            .push(Act::new('a', chatgpt::REGISTER_AGAIN, Does::Run));
    }
    item.acts
        .insert(0, Act::new(ENTER, chatgpt::CONTINUE, Does::Run));
    item
}

/// A sign-in waiting for the browser: the address in full on its own line, never cut.
fn signing_in(item: &mut Item, w: &chatgpt::SignInWait) {
    item.value = format!("{BUSY} Signing in");
    item.lines = vec![chatgpt::WAITING.into()];
    item.acts.clear();
    if let Some(url) = w.url.as_ref().filter(|_| !w.cancelling) {
        item.lines.push(words::OPEN_ADDRESS.into());
        item.lines.push(url.clone());
        item.acts
            .push(Act::new('c', words::COPY_ADDRESS, Does::Copy));
        item.acts
            .push(Act::new('o', chatgpt::OPEN_AGAIN, Does::Open));
    }
    item.lines.push(words::SIGN_IN_WAITS.into());
    item.acts.push(Act::new('x', words::CANCEL, Does::Remove));
}

/// What the last sign-in or sign-out of an account said.
fn note(s: &Settings, provider: &str, lines: &mut Vec<String>) {
    if let Some(n) = s.account_notes.get(provider) {
        lines.push(if n.error {
            format!("{BAD} {}", n.text)
        } else {
            n.text.clone()
        });
    }
}

/// The models a provider gives, as the model list has them: `(model, name)`, the hidden
/// ones included.
fn models_of(m: &AppModel, provider: &str) -> Vec<(String, String)> {
    let s = &m.settings;
    let mut list: Vec<(String, String)> = m
        .models
        .rows
        .iter()
        .filter(|r| r.provider == provider)
        .map(|r| {
            let model = r.id.split_once('/').map_or(r.id.as_str(), |(_, m)| m);
            (model.to_string(), r.name.clone())
        })
        .collect();
    let listed = s
        .cloud_models
        .get(provider)
        .cloned()
        .or_else(|| match s.servers.get(provider) {
            Some(Server::Reachable { models, .. }) => Some(models.clone()),
            _ => None,
        });
    for model in listed
        .into_iter()
        .flatten()
        .chain(s.hidden_models(provider))
    {
        if !list.iter().any(|(m, _)| *m == model) {
            list.push((model.clone(), model));
        }
    }
    list
}

/// How many models a provider gives, hidden ones left out.
fn shown_models(m: &AppModel, provider: &str) -> usize {
    let hidden = m.settings.hidden_models(provider);
    models_of(m, provider)
        .iter()
        .filter(|(id, _)| !hidden.contains(id))
        .count()
}

/// Whether a provider lets its models search the web: the plan's is off by default, every
/// other's on unless turned off.
pub(crate) fn web_search(s: &Settings, provider: &str, plan: bool) -> bool {
    if plan {
        return s.plan_search(provider);
    }
    s.value(&format!("providers.{provider}.web_search"))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn search_label(provider: &str, plan: bool) -> String {
    if plan {
        settings::PLAN_SEARCH.into()
    } else {
        words::fill(
            words::LET_SEARCH,
            &[("provider", &settings::provider_name(provider))],
        )
    }
}

fn block(m: &AppModel, row: &ProviderRow) -> Item {
    let s = &m.settings;
    let id = row.id().to_string();
    let now_ms = m.clock.unix * 1000;
    let mut item = Item {
        id: block_id(&id),
        kind: Kind::Block,
        label: row.name(),
        ..Item::default()
    };
    match row {
        ProviderRow::Account { account, .. } => {
            item.label = if id == CHATGPT {
                words::TILE_CHATGPT.into()
            } else {
                format!("{} · {id}", words::TILE_CHATGPT)
            };
            if let Some(w) = s.sign_ins.get(&id) {
                signing_in(&mut item, w);
                return item;
            }
            if s.signing_out.contains(&id) {
                item.value = format!("{BUSY} {}", chatgpt::SIGNING_OUT);
                return item;
            }
            match account.state {
                SignInState::SignedIn if account.plan_usage => {
                    item.value = format!("{DONE} {}", chatgpt::status(account));
                    let n = shown_models(m, &id);
                    if n > 0 {
                        item.lines.push(models_words(n));
                    }
                    item.lines.extend(s.plan_search_refused(&id));
                    item.acts = vec![
                        Act::new('g', chatgpt::MANAGE_USAGE, Does::Open),
                        Act::new('w', search_label(&id, true), Does::Run),
                        Act::new('m', words::MODELS, Does::Run),
                        Act::new('x', chatgpt::SIGN_OUT, Does::Remove),
                    ];
                }
                SignInState::SignedIn => {
                    item.value = format!("{WARN} {}", chatgpt::status(account));
                    item.acts = vec![
                        Act::new(ENTER, chatgpt::ENABLE, Does::Run),
                        Act::new('x', chatgpt::SIGN_OUT, Does::Remove),
                    ];
                }
                SignInState::Expired => {
                    item.value = format!("{BAD} {}", chatgpt::EXPIRED);
                    item.acts = vec![
                        Act::new(ENTER, chatgpt::CONTINUE, Does::Run),
                        Act::new('a', chatgpt::REGISTER_AGAIN, Does::Run),
                    ];
                }
                SignInState::SignedOut | SignInState::None => {
                    item.value = chatgpt::NOT_SIGNED_IN.into();
                    item.acts = vec![Act::new(ENTER, chatgpt::CONTINUE, Does::Run)];
                    if s.can_register_again(&id) {
                        item.acts
                            .push(Act::new('a', chatgpt::REGISTER_AGAIN, Does::Run));
                    }
                }
            }
            note(s, &id, &mut item.lines);
        }
        ProviderRow::Keyed { from, .. } => {
            let (state, works) = s.provider_state(row, now_ms);
            item.value = match (from, s.key_tests.get(&id)) {
                (KeyFrom::Missing, _) => format!("{UNKNOWN} {state}"),
                (_, Some(KeyTest::Testing)) => format!("{BUSY} {}", words::TESTING),
                (_, Some(KeyTest::Failed(why))) => {
                    item.lines.push(why.clone());
                    format!("{BAD} {NOT_WORKING}")
                }
                (_, Some(KeyTest::Done { check, message }))
                    if *check != low_types::KeyCheck::Works =>
                {
                    item.lines.push(message.clone());
                    format!("{BAD} {NOT_WORKING}")
                }
                _ => format!("{} {state}", glyph(works)),
            };
            let models = (!matches!(from, KeyFrom::Missing)).then(|| shown_models(m, &id));
            item.lines.insert(0, s.provider_facts(row, models));
            if let Some(e) = s.key_edit.as_ref().filter(|e| e.provider == id) {
                if e.saving {
                    item.lines.push(SAVING.into());
                }
                item.lines.extend(e.error.clone());
            }
            let search = Act::new('w', search_label(&id, false), Does::Run);
            item.acts = match from {
                KeyFrom::Missing => vec![Act::new(ENTER, words::ADD_KEY, Does::Run)],
                KeyFrom::Env(_) => vec![
                    Act::new('t', words::TEST, Does::Run),
                    Act::new('m', words::MODELS, Does::Run),
                    search,
                ],
                KeyFrom::Keychain | KeyFrom::File => vec![
                    Act::new('t', words::TEST, Does::Run),
                    Act::new('k', words::REPLACE_KEY, Does::Run),
                    Act::new('m', words::MODELS, Does::Run),
                    search,
                    Act::new('u', words::USAGE_THIS_MONTH, Does::Go),
                    Act::new('x', words::REMOVE, Does::Remove),
                ],
            };
        }
        ProviderRow::LocalServer { address, models } => {
            item.value = format!("{GOOD} Running");
            item.lines
                .push(format!("{address} · {}", models_words(*models)));
            item.acts = vec![Act::new('f', words::REFRESH, Does::Run)];
        }
        ProviderRow::Custom { address, .. } => {
            let (state, works) = s.provider_state(row, now_ms);
            item.value = match s.servers.get(&id) {
                Some(Server::Probing) => format!("{BUSY} {}", words::CHECKING),
                _ => format!("{} {state}", glyph(works)),
            };
            item.lines.push(format!("{address} · {OPENAI_COMPATIBLE}"));
            if let Some(Server::Unreachable(why)) = s.servers.get(&id) {
                item.lines.push(why.clone());
            }
            if let Some(d) = s.server_draft.as_ref().filter(|d| !d.new && d.name == id) {
                if d.saving {
                    item.lines.push(SAVING.into());
                }
                item.lines.extend(d.error.clone());
            }
            item.acts = vec![
                Act::new(ENTER, words::EDIT, Does::Run),
                Act::new('f', words::RETRY, Does::Run),
                Act::new('m', words::MODELS, Does::Run),
                Act::new('x', words::REMOVE, Does::Remove),
            ];
        }
    }
    item
}

fn glyph(works: Option<bool>) -> &'static str {
    match works {
        Some(true) => GOOD,
        Some(false) => BAD,
        None => UNKNOWN,
    }
}

fn models_words(n: usize) -> String {
    match n {
        1 => "1 model".into(),
        n => format!("{n} models"),
    }
}

/// A provider's Models list, under its block: one toggle a model, `[x]` shown.
fn model_items(m: &AppModel, provider: &str) -> Vec<Item> {
    let hidden = m.settings.hidden_models(provider);
    let list = models_of(m, provider);
    if list.is_empty() {
        return vec![Item {
            id: format!("{}#models#none", block_id(provider)),
            kind: Kind::Text,
            depth: 1,
            label: NO_MODELS_LISTED.into(),
            lines: vec![TEST_TO_LIST.into()],
            ..Item::default()
        }];
    }
    list.into_iter()
        .map(|(model, name)| {
            let shown = !hidden.contains(&model);
            Item {
                id: format!("{}#model#{model}", block_id(provider)),
                kind: Kind::Toggle(shown),
                depth: 1,
                label: name,
                value: if shown { "shown" } else { "hidden" }.into(),
                ..Item::default()
            }
        })
        .collect()
}

/// Default model: a choice with a filter, grouped as `default_model_groups` groups them.
fn default_model(m: &AppModel) -> Vec<Item> {
    let s = &m.settings;
    let Some(row) = super::row("default_model") else {
        return Vec::new();
    };
    let mut items = rows::row_items(m, &TerminalState::default(), row);
    let Some(item) = items.first_mut() else {
        return items;
    };
    if s.value("default_model").is_none() && model_choices(m).is_empty() {
        item.disabled = Some(NO_MODELS_YET.into());
        item.lines.push(SET_UP_FIRST.into());
    }
    let unread = s.plans_unread(&m.models.rows, m.models.rows_read);
    for (_, heading) in &unread {
        item.lines.push(settings::plan_unread(heading));
    }
    if !unread.is_empty() {
        item.acts.push(Act::new('f', words::RETRY, Does::Run));
    }
    items
}

/// The choices of Default model in order: `(id, heading)`.
fn model_choices(m: &AppModel) -> Vec<(String, String)> {
    m.settings
        .default_model_groups(&m.models.rows)
        .into_iter()
        .flat_map(|(heading, list)| list.into_iter().map(move |(id, _)| (id, heading.clone())))
        .collect()
}

// ---------------------------------------------------------------------------------------
// The inspector
// ---------------------------------------------------------------------------------------

pub(crate) fn detail(m: &AppModel, t: &TerminalState, item: &Item) -> Detail {
    let s = &m.settings;
    if let Some(row) = item.row().filter(|r| r.key().is_some()) {
        let mut d = rows::row_detail(m, row, item);
        if row.id == "default_model" {
            d.notes.extend(item.lines.iter().cloned());
        }
        return d;
    }
    let mut d = Detail {
        title: item.label.clone(),
        acts: item.acts.clone(),
        notes: item.disabled.clone().into_iter().collect(),
        ..Detail::default()
    };
    let Some(provider) = item.id.strip_prefix("provider.") else {
        if item.id == "+add-provider" {
            d.help = "ChatGPT plan, an Anthropic, OpenAI or OpenRouter key, or a server that \
                      speaks the OpenAI API."
                .into();
        }
        return d;
    };
    if let Some((provider, _)) = provider.split_once('#') {
        d.help = format!(
            "Shown models are in the pickers. Space hides or shows one ({}).",
            settings::provider_name(provider)
        );
        return d;
    }
    let account = s.accounts.iter().any(|a| a.provider == provider) || provider == CHATGPT;
    if account {
        d.help = chatgpt::CARD_BODY.into();
        if s.sign_ins.contains_key(provider) {
            d.notes.push(format!("{BUSY} {}", chatgpt::WAITING));
            d.notes.push(ADDRESS_HOLDS_NO_TOKEN.into());
            d.notes.push(words::SELECT_WITH_MOUSE.into());
        } else if s
            .account(provider)
            .is_some_and(|a| a.state == SignInState::SignedIn && a.plan_usage)
        {
            d.facts.push((
                settings::PLAN_SEARCH.into(),
                on_off(s.plan_search(provider)).into(),
            ));
            d.notes.push(settings::PLAN_SEARCH_NOTE.into());
        }
        return d;
    }
    d.help = KEY_NEVER_SHOWN.into();
    if let Some(k) = s.keys.iter().find(|k| k.provider == provider) {
        let stored = match &k.from {
            KeyFrom::Keychain => Some("the system keychain".to_string()),
            KeyFrom::File => Some("credentials.toml".to_string()),
            KeyFrom::Env(var) => Some(var.clone()),
            KeyFrom::Missing => None,
        };
        if let Some(stored) = stored {
            d.facts.push((words::STORED_IN.into(), stored));
        }
        if let KeyFrom::Env(var) = &k.from {
            d.notes
                .push(words::fill(words::KEY_FROM_ENV, &[("VAR", var)]));
        }
        if !matches!(k.from, KeyFrom::Missing) {
            d.facts.push((
                search_label(provider, false),
                on_off(web_search(s, provider, false)).into(),
            ));
        }
    }
    if s.custom_servers().iter().any(|c| c == provider) {
        d.facts
            .push((words::STORED_IN.into(), super::scope_file(m).1.to_string()));
        d.facts
            .push((String::new(), format!("[providers.{provider}]")));
    }
    d.notes.push(settings::key_help(file_store(m, t)).into());
    d
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

// ---------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------

fn ui(a: A) -> UiAction {
    UiAction::Settings(a)
}

fn act_on(item: &Item, key: char) -> bool {
    item.acts.iter().any(|a| a.key == key)
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    if item.id == "+add-provider" {
        return add_provider(m, t, item, input);
    }
    if let Some(rest) = item.id.strip_prefix("provider.") {
        if let Some((provider, model)) = rest.split_once("#model#") {
            return match input {
                Input::Enter | Input::Space => {
                    let hidden = s.hidden_models(provider).iter().any(|h| h == model);
                    Step::Do(vec![ui(A::HideModel {
                        provider: provider.into(),
                        model: model.into(),
                        hidden: !hidden,
                    })])
                }
                _ => Step::Nothing,
            };
        }
        if rest.contains('#') {
            return Step::Nothing;
        }
        return provider_input(m, t, item, rest, input);
    }
    match (item.id.as_str(), input) {
        ("default_model", Input::Act('f')) => {
            let unread = s.plans_unread(&m.models.rows, m.models.rows_read);
            Step::Do(
                unread
                    .into_iter()
                    .map(|(p, _)| ui(A::RetryPlanModels(p)))
                    .collect(),
            )
        }
        ("default_model", Input::Enter) => {
            if let Some(why) = &item.disabled {
                return Step::Say(why.clone());
            }
            let choices = model_choices(m);
            let at = s
                .str("default_model")
                .and_then(|d| choices.iter().position(|(id, _)| id == d))
                .unwrap_or(0);
            Step::Edit(Editor::Choice {
                title: item.label.clone(),
                choices: choices.into_iter().map(|(id, h)| (id, Some(h))).collect(),
                at,
                filter: true,
            })
        }
        ("default_model", Input::Pick(i)) => match model_choices(m).into_iter().nth(i) {
            Some((id, _)) => Step::settings(A::Set {
                key: "default_model".into(),
                value: Value::String(id),
            }),
            None => Step::Nothing,
        },
        ("secrets.store", Input::Pick(i)) => {
            let Some(row) = item.row() else {
                return Step::Nothing;
            };
            let Some(c) = row.choices().get(i) else {
                return Step::Nothing;
            };
            store_change(m, c.value.json())
        }
        ("secrets.store", Input::Reset) if item.disabled.is_none() => {
            if s.str("secrets.store").is_none_or(|v| v == "keychain") {
                return Step::Say(words::ALREADY_DEFAULT.into());
            }
            store_change(m, Value::Null)
        }
        (_, input) => match item.row().filter(|r| r.key().is_some()) {
            Some(row) => rows::row_input(m, row, item, input),
            None => Step::Nothing,
        },
    }
}

/// A change of the key store asks first: keys saved in the other store are not read any
/// more, and LOW never moves them.
fn store_change(m: &AppModel, to: Value) -> Step {
    let now = m.settings.str("secrets.store").unwrap_or("keychain");
    let to_file = to.as_str() == Some("file");
    if to_file == (now == "file") {
        return Step::Nothing;
    }
    let question = if to_file {
        words::STORE_FILE_QUESTION
    } else {
        words::STORE_KEYCHAIN_QUESTION
    };
    confirm(
        question.into(),
        Some(words::STORE_DETAIL),
        Step::settings(A::Set {
            key: "secrets.store".into(),
            value: to,
        }),
    )
}

/// The secret field for a provider's key, its help naming the store.
fn key_field(m: &AppModel, t: &TerminalState) -> Step {
    Step::Edit(Editor::Secret {
        help: settings::key_help(file_store(m, t)).into(),
    })
}

/// Save a typed key and test it: one step, so the key is in the reducer only.
fn save_key(provider: &str, key: ApiKey) -> Step {
    if key.is_blank() {
        return Step::Nothing;
    }
    Step::Do(vec![
        ui(A::EditKey(provider.into())),
        ui(A::KeyDraft(key)),
        ui(A::SaveKey),
    ])
}

fn sign_in(provider: &str, consent: bool, fresh: bool) -> Step {
    Step::settings(A::SignIn {
        provider: provider.into(),
        consent,
        fresh,
    })
}

fn provider_input(
    m: &AppModel,
    t: &mut TerminalState,
    item: &Item,
    provider: &str,
    input: Input,
) -> Step {
    let s = &m.settings;
    let row = s.providers().into_iter().find(|r| r.id() == provider);
    let key = match input {
        Input::Enter | Input::Act(ENTER) => {
            if act_on(item, ENTER) {
                ENTER
            } else {
                return act_popup(item);
            }
        }
        Input::Pick(i) => match item.acts.get(i) {
            Some(a) => a.key,
            None => return Step::Nothing,
        },
        Input::Act(c) if act_on(item, c) => c,
        Input::Act('e') if s.custom_servers().iter().any(|c| c == provider) => {
            return Step::Ask(Ask::Edit {
                file: super::scope_file(m).0,
                key: Some(format!("providers.{provider}")),
            });
        }
        Input::Act('k') => {
            if let Some(ProviderRow::Keyed {
                from: KeyFrom::Env(var),
                ..
            }) = &row
            {
                return Step::Say(words::fill(words::KEY_FROM_ENV, &[("VAR", var)]));
            }
            return Step::Nothing;
        }
        Input::Secret(key) => return save_key(provider, key),
        Input::Form { fields, secret } => {
            let address = fields.first().cloned().unwrap_or_default();
            return save_server(m, provider, false, address, secret);
        }
        Input::Cancel => return Step::Nothing,
        _ => return Step::Nothing,
    };
    let plan = matches!(row, Some(ProviderRow::Account { .. })) || row.is_none();
    match (key, &row) {
        // The plan card, an expired or signed-out account: Continue with ChatGPT.
        (ENTER, None) => sign_in(provider, false, false),
        (ENTER, Some(ProviderRow::Account { account, .. })) => {
            let consent = account.state == SignInState::SignedIn && !account.plan_usage;
            sign_in(provider, consent, false)
        }
        (ENTER, Some(ProviderRow::Keyed { .. })) | ('k', _) => key_field(m, t),
        (ENTER, Some(ProviderRow::Custom { address, .. })) => Step::Edit(Editor::Form(vec![
            Field {
                label: words::SERVER_ADDRESS.into(),
                placeholder: words::SERVER_ADDRESS_PLACEHOLDER.into(),
                text: address.clone(),
                secret: false,
            },
            Field {
                label: words::SERVER_KEY.into(),
                secret: true,
                ..Field::default()
            },
        ])),
        ('a', _) => sign_in(provider, false, true),
        ('c', _) => match s.sign_ins.get(provider).and_then(|w| w.url.clone()) {
            Some(url) => Step::Ask(Ask::Copy(url)),
            None => Step::Nothing,
        },
        ('o', _) => Step::settings(A::OpenSignInAgain(provider.into())),
        ('x', _) if s.sign_ins.contains_key(provider) => {
            Step::settings(A::CancelSignIn(provider.into()))
        }
        ('x', Some(ProviderRow::Account { .. })) => confirm(
            SIGN_OUT_QUESTION.into(),
            Some(SIGN_OUT_DETAIL),
            Step::settings(A::SignOut(provider.into())),
        ),
        ('x', Some(ProviderRow::Keyed { .. })) => confirm(
            words::fill(
                words::REMOVE_KEY_QUESTION,
                &[("provider", &settings::provider_name(provider))],
            ),
            Some(words::REMOVE_KEY_DETAIL),
            Step::settings(A::RemoveKey(provider.into())),
        ),
        ('x', Some(ProviderRow::Custom { .. })) => confirm(
            words::fill(words::REMOVE_SERVER_QUESTION, &[("server", provider)]),
            Some(words::REMOVE_SERVER_DETAIL),
            Step::settings(A::RemoveServer(provider.into())),
        ),
        ('g', _) => Step::settings(A::ManageUsage),
        ('t', _) => Step::settings(A::TestKey(provider.into())),
        ('f', _) => Step::settings(A::ListModels(provider.into())),
        ('w', _) => Step::settings(A::PlanSearch {
            provider: provider.into(),
            on: !web_search(s, provider, plan),
        }),
        ('m', _) => {
            let id = format!("{}#models", item.id);
            if !t.open.remove(&id) {
                t.open.insert(id);
            }
            Step::Nothing
        }
        ('u', _) => Step::Do(vec![
            UiAction::Usage(UsageAction::Open {
                range: Some(UsageRange::Month),
                session: None,
            }),
            UiAction::Usage(UsageAction::Provider(Some(provider.into()))),
        ]),
        _ => Step::Nothing,
    }
}

/// The server's form was saved: check the name and the address, then save it.
fn save_server(m: &AppModel, name: &str, new: bool, address: String, key: Option<ApiKey>) -> Step {
    let s = &m.settings;
    let name = name.trim().to_string();
    let address = address.trim().to_string();
    if new && let Some(p) = s.account_name_problem(&name) {
        return Step::Say(p);
    }
    if !(address.starts_with("http://") || address.starts_with("https://")) {
        return Step::Say(words::ADDRESS.into());
    }
    let mut out = vec![if new {
        ui(A::AddServer)
    } else {
        ui(A::EditServer(name.clone()))
    }];
    if new {
        out.push(ui(A::Draft(settings::Draft::ServerName, name)));
    }
    out.push(ui(A::Draft(settings::Draft::ServerAddress, address)));
    if let Some(k) = key.filter(|k| !k.is_blank()) {
        out.push(ui(A::ServerKey(k)));
    }
    out.push(ui(A::SaveServer));
    Step::Do(out)
}

/// The five tiles of "Add a provider", with their letters.
const TILES: [(char, &str); 5] = [
    ('c', words::TILE_CHATGPT),
    ('a', words::TILE_ANTHROPIC),
    ('o', words::TILE_OPENAI),
    ('r', words::TILE_OPENROUTER),
    ('s', words::TILE_SERVER),
];

fn add_provider(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    const ID: &str = "+add-provider";
    let input = match input {
        Input::Act(c) => match TILES.iter().position(|(k, _)| *k == c) {
            Some(i) => Input::Pick(i),
            None => return Step::Nothing,
        },
        other => other,
    };
    match input {
        Input::Enter => act_popup(item),
        Input::Pick(0) if s.plan_card() => sign_in(CHATGPT, false, false),
        Input::Pick(0) => {
            mark(t, ID, "account");
            Step::Edit(Editor::Text {
                placeholder: "chatgpt-work".into(),
                text: String::new(),
            })
        }
        Input::Pick(i @ 1..=3) => {
            let provider = ["anthropic", "openai", "openrouter"][i - 1];
            mark(t, ID, provider);
            key_field(m, t)
        }
        Input::Pick(4) => Step::Edit(Editor::Form(vec![
            Field {
                label: words::SERVER_NAME.into(),
                placeholder: words::SERVER_NAME_PLACEHOLDER.into(),
                ..Field::default()
            },
            Field {
                label: words::SERVER_ADDRESS.into(),
                placeholder: words::SERVER_ADDRESS_PLACEHOLDER.into(),
                ..Field::default()
            },
            Field {
                label: words::SERVER_KEY.into(),
                secret: true,
                ..Field::default()
            },
        ])),
        Input::Text(name) => {
            take_mark(t, ID);
            let name = name.trim().to_string();
            if let Some(p) = s.account_name_problem(&name) {
                return Step::Say(p);
            }
            Step::Do(vec![
                ui(A::AddAccount),
                ui(A::AccountName(name)),
                ui(A::SaveAccount),
            ])
        }
        Input::Secret(key) => match take_mark(t, ID) {
            Some(provider) => save_key(&provider, key),
            None => Step::Nothing,
        },
        Input::Form { fields, secret } => {
            let name = fields.first().cloned().unwrap_or_default();
            let address = fields.get(1).cloned().unwrap_or_default();
            save_server(m, &name, true, address, secret)
        }
        Input::Cancel => {
            take_mark(t, ID);
            Step::Nothing
        }
        _ => Step::Nothing,
    }
}

// ---------------------------------------------------------------------------------------
// Shared by the lane's pages
// ---------------------------------------------------------------------------------------

/// Enter on a block without an action of its own: a popup of its letters, each with its
/// key beside it. The choice comes back as [`Input::Pick`] of the act's index.
pub(crate) fn act_popup(item: &Item) -> Step {
    if item.acts.is_empty() {
        return Step::Nothing;
    }
    Step::Edit(Editor::Choice {
        title: item.label.clone(),
        choices: item
            .acts
            .iter()
            .map(|a| (a.label.clone(), Some(a.key.to_string())))
            .collect(),
        at: 0,
        filter: false,
    })
}

/// Remember which editor an item opened, for the input that comes back (two editors on
/// one item: a name and a path, a tile's key). Kept in [`TerminalState::open`] as
/// `<id>@<what>`.
pub(crate) fn mark(t: &mut TerminalState, id: &str, what: &str) {
    t.open.retain(|o| !o.starts_with(&format!("{id}@")));
    t.open.insert(format!("{id}@{what}"));
}

/// The editor an item opened, forgotten once read.
pub(crate) fn take_mark(t: &mut TerminalState, id: &str) -> Option<String> {
    let prefix = format!("{id}@");
    let found = t.open.iter().find(|o| o.starts_with(&prefix)).cloned()?;
    t.open.remove(&found);
    Some(found[prefix.len()..].to_string())
}
