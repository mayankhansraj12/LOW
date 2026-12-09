//! Settings › Providers (ui-spec.md 6.4, plan-frontier 5.4): the "Use your ChatGPT plan"
//! card until ChatGPT has been signed in to, then one card per provider, "Add a provider"
//! as a row of tiles, the defaults, where keys are kept (`[secrets] store`, asked before
//! it changes), and the line about config.toml. The intro and a key's help name the store
//! really used (plan-tui-settings 4.3).
//!
//! A provider's card has a monogram tile (ink, one letter; no third-party logos), its name
//! and a state line with a dot from its last key test ("Connected · tested today, 420 ms"),
//! a line of facts, and its actions: Test, Replace key, Models (a menu with a toggle each,
//! writing `[providers.<id>] hide`), Usage this month, Remove…. Tests run only on a click;
//! nothing polls. A ChatGPT account keeps OpenAI's words (6.4).
//!
//! Keys go through secret fields: drawn as dots, never logged, never in a tooltip. A
//! ChatGPT account shows who is signed in, never a token.

use super::{
    Page, applies_note, gap, keychain_off, keys_in_file, rows_of, small, subheading, table_card,
};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{
    self, Button, Card, Chip, Menu, MenuEntry, MenuItem, Spinner, TextField, Toggle,
};
use egui::{Align, Color32, Layout, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use low_types::KeyCheck;
use low_types::{AccountInfo, SignInState, UsageRange};
use low_view::app::settings::{
    self, Draft, KeyFrom, KeyTest, ProviderRow, Section, SettingsAction, provider_name,
};
use low_view::app::usage::UsageAction;
use low_view::app::{ApiKey, UiAction, chatgpt};
use low_view::words;
use serde_json::Value;
use std::path::PathBuf;

/// The monogram tile's side.
const TILE: f32 = 32.0;
/// The help line under a key field, naming the store used.
pub fn key_help(ctx: &egui::Context, s: &settings::Settings) -> &'static str {
    settings::key_help(keys_in_file(ctx, s))
}
/// The group of tiles that add a provider, and its tiles.
pub const ADD_A_PROVIDER: &str = crate::ui::a11y::names::ADD_A_PROVIDER;
const TILES: [&str; 6] = [
    "ChatGPT plan",
    "Anthropic key",
    "OpenAI key",
    "OpenRouter",
    "Venice",
    "A server I run",
];

pub fn show(ui: &mut Ui, p: &mut Page) {
    if p.s.plan_card() {
        plan_card(ui, p);
        gap(ui);
    }
    let rows = p.s.providers();
    Card::new().show(ui, |ui| {
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            let id = format!("provider.{}", row.id());
            let name = row.name();
            super::lit(ui, p.lit(&id), |ui| {
                widgets::group(ui, &name, |ui| provider_card(ui, p, row))
            });
        }
    });
    gap(ui);
    add_tiles(ui, p);
    if p.s.account_draft.is_some() {
        gap(ui);
        account_form(ui, p);
    }
    if p.s.server_draft.is_some() {
        gap(ui);
        server_form(ui, p);
    }
    gap(ui);
    subheading(ui, "Defaults");
    table_card(
        ui,
        p,
        rows_of(Section::Providers, &["default_model", "default_effort"]),
    );
    gap(ui);
    where_keys(ui, p);
    gap(ui);
    ui.horizontal(|ui| {
        small(ui, low_view::app::settings::SAVED_IN_PLACE);
    });
    if ui
        .add(Button::new("Open config.toml").ghost().icon(Icon::External))
        .clicked()
    {
        p.send(SettingsAction::Reveal(PathBuf::from(
            &p.s.facts.config_file,
        )));
    }
}

fn store_id() -> egui::Id {
    egui::Id::unique("low-settings-store-ask")
}

/// A change of "Keep keys and sign-ins in" waits for its question.
pub fn ask_store(ctx: &egui::Context, to: Value) {
    ctx.data_mut(|d| d.insert_temp(store_id(), to));
}

/// "Where keys are kept": `[secrets] store`, disabled while `LOW_KEYCHAIN=off` decides for
/// this run, and the question before a change (keys saved in the other store are not read
/// any more, and LOW never moves them).
fn where_keys(ui: &mut Ui, p: &mut Page) {
    subheading(ui, words::WHERE_KEYS);
    let rows = rows_of(Section::Providers, &["secrets.store"]);
    let off = keychain_off(ui.ctx());
    Card::new().show(ui, |ui| {
        for row in &rows {
            ui.add_enabled_ui(!off, |ui| super::table_row(ui, p, row));
        }
    });
    if off {
        ui.add_space(look(ui).tokens().space.sp6);
        small(ui, words::KEYCHAIN_OFF);
    } else {
        applies_note(ui, &rows);
    }
    let ctx = ui.ctx().clone();
    let Some(to) = ctx.data(|d| d.get_temp::<Value>(store_id())) else {
        return;
    };
    let question = if to.as_str() == Some("file") {
        words::STORE_FILE_QUESTION
    } else {
        words::STORE_KEYCHAIN_QUESTION
    };
    // The answer is the choice's own label, as on the Mac.
    let choice = rows
        .first()
        .and_then(|r| r.choices().iter().find(|c| c.value.json() == to))
        .map_or("Change", |c| c.label);
    match widgets::Dialog::new("low-settings-store", question)
        .text(words::STORE_DETAIL)
        .action(widgets::DialogAction::cancel("Cancel"))
        .action(widgets::DialogAction::main(choice))
        .show(&ctx, |_| ())
    {
        Some(widgets::DialogOutcome::Action(1)) => {
            ctx.data_mut(|d| d.remove::<Value>(store_id()));
            p.set("secrets.store", to);
        }
        Some(_) => ctx.data_mut(|d| d.remove::<Value>(store_id())),
        None => {}
    }
}

/// "Add a provider": a tile each, which opens its setup in place.
fn add_tiles(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    widgets::group(ui, ADD_A_PROVIDER, |ui| {
        Card::new().padded().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = t.space.sp8;
            let w = ui.available_width();
            super::text(ui, ADD_A_PROVIDER, Type::UiMedium, c.text, w);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(t.space.sp8, t.space.sp8);
                for (k, label) in TILES.iter().enumerate() {
                    if ui
                        .add(Button::new(*label).small().icon(Icon::Plus))
                        .clicked()
                    {
                        match k {
                            0 => p.send(SettingsAction::AddAccount),
                            1 => p.send(SettingsAction::EditKey("anthropic".into())),
                            2 => p.send(SettingsAction::EditKey("openai".into())),
                            3 => p.send(SettingsAction::EditKey("openrouter".into())),
                            4 => p.send(SettingsAction::EditKey("venice".into())),
                            _ => p.send(SettingsAction::AddServer),
                        }
                    }
                }
            });
        });
    });
}

/// The monogram tile: one letter on `ink`.
fn monogram(ui: &mut Ui, name: &str) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let (rect, _) = ui.allocate_exact_size(vec2(TILE, TILE), Sense::hover());
    ui.painter()
        .rect_filled(rect, theme::corner(t.radius.sm), c.ink);
    let letter: String = name
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_default();
    let g = look.layout(ui.ctx(), letter, Type::UiStrong, c.background, Fit::Extend);
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, c.background);
}

/// One provider: the tile, the name and its state at the right, the facts, the actions.
fn provider_card(ui: &mut Ui, p: &mut Page, row: &ProviderRow) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let editing =
        p.s.key_edit
            .as_ref()
            .filter(|e| e.provider == row.id())
            .cloned();
    let id = row.id().to_string();
    let models: Vec<(String, String)> = p
        .model
        .models
        .rows
        .iter()
        .filter(|r| r.provider == id)
        .map(|r| {
            (
                r.id.split_once('/')
                    .map_or(r.id.as_str(), |(_, m)| m)
                    .to_string(),
                r.name.clone(),
            )
        })
        .collect();
    let hidden = p.s.hidden_models(&id);
    let shown = models.len();
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(
            t.space.sp12 as i8,
            t.space.sp12 as i8,
        ))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp12;
                monogram(ui, &row.name());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = t.space.sp4;
                    // The name, its chip, and the state at the right.
                    ui.horizontal(|ui| {
                        super::text(ui, &row.name(), Type::UiMedium, c.text, 160.0);
                        match row {
                            ProviderRow::Account { .. } => {
                                ui.add(Chip::new("ChatGPT plan").quiet());
                            }
                            ProviderRow::Keyed {
                                from: KeyFrom::Env(_),
                                ..
                            } => {
                                ui.add(Chip::new("Environment").quiet());
                            }
                            ProviderRow::Custom { .. } => {
                                ui.add(Chip::new("OpenAI-compatible").quiet());
                            }
                            _ => {}
                        }
                        if !matches!(row, ProviderRow::Account { .. }) {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                state_line(ui, p, row);
                            });
                        }
                    });
                    // An account's line is OpenAI's sentence, shown whole; the others' a
                    // line of facts.
                    match row {
                        ProviderRow::Account { .. } => status_line(ui, p, row),
                        _ => {
                            let count = p.model.models.rows_read.then_some(shown);
                            let facts = p.s.provider_facts(row, count);
                            super::text(
                                ui,
                                &facts,
                                Type::Small,
                                c.text_muted,
                                ui.available_width(),
                            );
                            test_result(ui, p, row);
                        }
                    }
                    if let ProviderRow::Account { id, account, .. } = row
                        && account.state != SignInState::None
                    {
                        plan_search(ui, p, id);
                    }
                    if editing.is_none() {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = t.space.sp8;
                            actions(ui, p, row, &models, &hidden);
                        });
                    }
                });
            });
        });
    if let Some(e) = editing {
        key_form(
            ui,
            p,
            &e.provider,
            e.draft.expose(),
            e.saving,
            e.error.as_deref(),
        );
    }
}

/// The dot and the state at the right of a card's name.
fn state_line(ui: &mut Ui, p: &Page, row: &ProviderRow) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let now_ms = p.model.clock.unix * 1000;
    let (words, works) = p.s.provider_state(row, now_ms);
    let dot = match works {
        Some(true) => Some(c.success),
        Some(false) => Some(c.error),
        None => None,
    };
    let g = look.layout(ui.ctx(), &words, Type::Small, c.text_muted, Fit::Extend);
    let size = t.size.fixed.status_glyph;
    let lead = dot.map_or(0.0, |_| size + t.space.sp4);
    let (rect, resp) = ui.allocate_exact_size(vec2(lead + g.size().x, g.size().y), Sense::hover());
    if let Some(ink) = dot {
        icons::paint(
            ui.painter(),
            Glyph::Dot,
            pos2(rect.left() + size / 2.0, rect.center().y),
            size,
            ink,
        );
    }
    ui.painter()
        .galley(pos2(rect.left() + lead, rect.top()), g, c.text_muted);
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
}

/// A card's actions, in reading order (plan-frontier 5.4).
fn actions(
    ui: &mut Ui,
    p: &mut Page,
    row: &ProviderRow,
    models: &[(String, String)],
    hidden: &[String],
) {
    let id = row.id().to_string();
    match row {
        ProviderRow::Account { account, .. } => account_actions(ui, p, &id, account),
        ProviderRow::Keyed { from, .. } => match from {
            KeyFrom::Keychain | KeyFrom::File => {
                test_button(ui, p, &id);
                if ui.add(Button::new("Replace key").small()).clicked() {
                    p.send(SettingsAction::EditKey(id.clone()));
                }
                models_menu(ui, p, &id, models, hidden);
                if ui
                    .add(
                        Button::new("Usage this month")
                            .small()
                            .icon(Icon::ChevronRight),
                    )
                    .clicked()
                {
                    p.out.push(UiAction::Usage(UsageAction::Open {
                        range: Some(UsageRange::Month),
                        session: None,
                    }));
                }
                if ui
                    .add(Button::new("Remove\u{2026}").ghost().danger().small())
                    .clicked()
                {
                    p.send(SettingsAction::RemoveKey(id.clone()));
                }
            }
            KeyFrom::Env(_) => {
                test_button(ui, p, &id);
                models_menu(ui, p, &id, models, hidden);
            }
            KeyFrom::Missing => {
                if ui.add(Button::new("Add key").small()).clicked() {
                    p.send(SettingsAction::EditKey(id));
                }
            }
        },
        ProviderRow::LocalServer { .. } => {
            if ui.add(Button::new("Refresh").small()).clicked() {
                p.send(SettingsAction::ListModels(id));
            }
        }
        ProviderRow::Custom { .. } => {
            if ui.add(Button::new("Edit").small()).clicked() {
                p.send(SettingsAction::EditServer(id.clone()));
            }
            if ui.add(Button::new("Retry").small()).clicked() {
                p.send(SettingsAction::ListModels(id.clone()));
            }
            if ui
                .add(Button::new("Remove").ghost().danger().small())
                .clicked()
            {
                p.send(SettingsAction::RemoveServer(id));
            }
        }
    }
}

/// "Models": the provider's models, each switched on while the pickers show it.
fn models_menu(
    ui: &mut Ui,
    p: &mut Page,
    id: &str,
    models: &[(String, String)],
    hidden: &[String],
) {
    let mut list: Vec<(String, String)> = models.to_vec();
    for h in hidden {
        if !list.iter().any(|(m, _)| m == h) {
            list.push((h.clone(), h.clone()));
        }
    }
    let mut entries: Vec<MenuEntry> = list
        .iter()
        .map(|(_, name)| MenuEntry::Item(MenuItem::new(name.as_str())))
        .collect();
    if entries.is_empty() {
        entries.push(MenuEntry::Item(
            MenuItem::new("No models listed yet").disabled("Test the key to list them"),
        ));
    }
    let anchor = ui.add(Button::new("Models").small().menu());
    let mut menu = Menu::new(&entries).name("Models");
    for (k, (m, _)) in list.iter().enumerate() {
        menu = menu.checked(k, !hidden.contains(m));
    }
    if let Some(k) = menu.show(ui, &anchor)
        && let Some((m, _)) = list.get(k)
    {
        p.send(SettingsAction::HideModel {
            provider: id.to_string(),
            model: m.clone(),
            hidden: !hidden.contains(m),
        });
    }
}

/// "Use your ChatGPT plan" (OpenAI's guidelines): what it is, and "Continue with ChatGPT".
fn plan_card(ui: &mut Ui, p: &mut Page) {
    widgets::group(ui, chatgpt::CARD_TITLE, |ui| plan_card_body(ui, p));
}

fn plan_card_body(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let id = chatgpt::CHATGPT;
    Card::new().padded().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = t.space.sp8;
        let w = ui.available_width();
        super::text(ui, chatgpt::CARD_TITLE, Type::UiMedium, c.text, w);
        super::text(ui, chatgpt::CARD_BODY, Type::Small, c.text_muted, w);
        if p.s.sign_ins.contains_key(id) {
            ui.horizontal(|ui| {
                ui.add(Spinner::row());
                super::text(ui, chatgpt::WAITING, Type::Small, c.text, w);
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = t.space.sp8;
            widgets::trailing(ui, "plan", |ui| {
                account_actions(ui, p, id, &AccountInfo::default());
            });
        });
        account_note(ui, p, id);
    });
}

/// The buttons of an account, in reading order: what it can do in its state.
fn account_actions(ui: &mut Ui, p: &mut Page, id: &str, account: &AccountInfo) {
    let sign_in = |consent, fresh| SettingsAction::SignIn {
        provider: id.to_string(),
        consent,
        fresh,
    };
    if let Some(w) = p.s.sign_ins.get(id) {
        let cancelling = w.cancelling;
        let ready = w.url.is_some() && !cancelling;
        let again = Button::new(chatgpt::OPEN_AGAIN).small();
        let again = if ready {
            again
        } else {
            again.disabled("The page is not ready yet")
        };
        if ui.add(again).clicked() {
            p.send(SettingsAction::OpenSignInAgain(id.to_string()));
        }
        if ui
            .add(Button::new("Cancel").ghost().small().loading(cancelling))
            .clicked()
        {
            p.send(SettingsAction::CancelSignIn(id.to_string()));
        }
        return;
    }
    if p.s.signing_out.contains(id) {
        ui.add(
            Button::new(chatgpt::SIGN_OUT)
                .ghost()
                .danger()
                .small()
                .loading(true),
        );
        return;
    }
    if account.state == SignInState::SignedIn {
        if account.plan_usage {
            if ui
                .add(Button::new(chatgpt::MANAGE_USAGE).ghost().small())
                .clicked()
            {
                p.send(SettingsAction::ManageUsage);
            }
        } else if ui
            .add(Button::new(chatgpt::ENABLE).primary().small())
            .clicked()
        {
            p.send(sign_in(true, false));
        }
        if ui
            .add(Button::new(chatgpt::SIGN_OUT).ghost().danger().small())
            .clicked()
        {
            p.send(SettingsAction::SignOut(id.to_string()));
        }
        return;
    }
    if p.s.can_register_again(id)
        && ui
            .add(Button::new(chatgpt::REGISTER_AGAIN).ghost().small())
            .clicked()
    {
        p.send(sign_in(false, true));
    }
    // Text only until OpenAI's approved ChatGPT mark is in the icon set.
    if ui
        .add(Button::new(chatgpt::CONTINUE).primary().small())
        .clicked()
    {
        p.send(sign_in(false, false));
    }
}

/// The open "Add another ChatGPT account" row: the slot's name, "Save and sign in" and
/// "Cancel". The account is used only for the models chosen under it.
fn account_form(ui: &mut Ui, p: &mut Page) {
    let Some(d) = p.s.account_draft.clone() else {
        return;
    };
    let look = look(ui);
    let t = look.tokens();
    Card::new().padded().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = t.space.sp8;
        let w = ui.available_width();
        let title = super::text(
            ui,
            chatgpt::ADD_ACCOUNT,
            Type::UiMedium,
            look.colors().text,
            w,
        );
        title.widget_info(|| WidgetInfo::labeled(Role::Heading, true, chatgpt::ADD_ACCOUNT));
        let mut name = d.name.clone();
        let mut submit = false;
        let r = ui.add(
            TextField::new(&mut name, chatgpt::ACCOUNT_NAME)
                .labelled()
                .placeholder("chatgpt-work")
                .help(chatgpt::ADD_ACCOUNT_HELP)
                .error(d.error.as_deref()),
        );
        submit |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if name != d.name {
            p.send(SettingsAction::AccountName(name));
        }
        ui.horizontal(|ui| {
            let ready = !d.name.trim().is_empty();
            if ui
                .add(
                    Button::new(chatgpt::SAVE_AND_SIGN_IN)
                        .primary()
                        .small()
                        .enabled(ready)
                        .loading(d.saving),
                )
                .clicked()
            {
                submit = true;
            }
            if ui.add(Button::new("Cancel").ghost().small()).clicked() {
                p.send(SettingsAction::CancelAccount);
            }
        });
        if submit {
            p.send(SettingsAction::SaveAccount);
        }
    });
}

/// What the last sign-in or sign-out said, under the account.
/// A ChatGPT plan's "Let ChatGPT search the web" (`[providers.<id>] web_search`), its note,
/// and what it says when models refused the plan's search (`refusals.toml`).
fn plan_search(ui: &mut Ui, p: &mut Page, id: &str) {
    let c = look(ui).colors();
    let mut on = p.s.plan_search(id);
    if ui
        .add(Toggle::new(&mut on, settings::PLAN_SEARCH))
        .changed()
    {
        p.send(SettingsAction::PlanSearch {
            provider: id.to_string(),
            on,
        });
    }
    super::text(
        ui,
        settings::PLAN_SEARCH_NOTE,
        Type::Small,
        c.text_muted,
        420.0,
    );
    if let Some(line) = p.s.plan_search_refused(id) {
        super::text(ui, &line, Type::Small, c.warning, 420.0);
    }
}

fn account_note(ui: &mut Ui, p: &Page, id: &str) {
    let c = look(ui).colors();
    if let Some(n) = p.s.account_notes.get(id) {
        let ink = if n.error { c.error } else { c.warning };
        super::text(ui, &n.text, Type::Small, ink, 420.0);
    }
}

/// What this run's key test said, under the facts: nothing while it runs or when it worked.
fn test_result(ui: &mut Ui, p: &Page, row: &ProviderRow) {
    let c = look(ui).colors();
    if let Some(test) = p.s.key_tests.get(row.id()) {
        let (line, ink) = match test {
            KeyTest::Testing
            | KeyTest::Done {
                check: KeyCheck::Works,
                ..
            } => return,
            KeyTest::Done { message, .. } => (message.clone(), c.warning),
            KeyTest::Failed(m) => (m.clone(), c.error),
        };
        super::text(ui, &line, Type::Small, ink, 420.0);
    }
}

fn test_button(ui: &mut Ui, p: &mut Page, id: &str) {
    let testing = matches!(p.s.key_tests.get(id), Some(KeyTest::Testing));
    if ui
        .add(Button::new("Test").small().loading(testing))
        .clicked()
    {
        p.send(SettingsAction::TestKey(id.to_string()));
    }
}

/// The status line: a glyph, then where the key is or what the server said.
fn status_line(ui: &mut Ui, p: &Page, row: &ProviderRow) {
    let look = look(ui);
    let c = look.colors();
    let text = p.s.status_line(row);
    let (mark, color): (Option<icons::Mark>, Color32) = match row {
        ProviderRow::Account { id, .. } if p.s.sign_ins.contains_key(id) => {
            (Some(Glyph::Spinner.into()), c.text_muted)
        }
        ProviderRow::Account { account, .. } => match account.state {
            SignInState::SignedIn if account.plan_usage => (Some(Glyph::Check.into()), c.success),
            SignInState::SignedIn => (Some(Icon::Alert.into()), c.warning),
            SignInState::Expired => (Some(Icon::Error.into()), c.error),
            _ => (None, c.text_muted),
        },
        ProviderRow::Keyed {
            from: KeyFrom::Keychain | KeyFrom::File,
            ..
        } => (Some(Glyph::Check.into()), c.success),
        ProviderRow::LocalServer { .. } => (Some(Glyph::Dot.into()), c.success),
        ProviderRow::Custom {
            reachable: Some(false),
            ..
        } => (Some(Icon::Error.into()), c.error),
        _ => (None, c.text_muted),
    };
    let ink = if color == c.error {
        c.error
    } else {
        c.text_muted
    };
    let size = look.tokens().size.fixed.icon_sm;
    let lead = mark.map_or(0.0, |_| size + 4.0);
    // An account's line is the plan's sentence, shown whole.
    let fit = match row {
        ProviderRow::Account { .. } => Fit::Wrap(360.0),
        _ => Fit::Truncate(360.0),
    };
    let g = look.layout(ui.ctx(), &text, Type::Small, ink, fit);
    let (rect, _) = ui.allocate_exact_size(vec2(lead + g.size().x, g.size().y), Sense::hover());
    if let Some(m) = mark {
        icons::paint(
            ui.painter(),
            m,
            pos2(rect.left() + size / 2.0, rect.center().y),
            size,
            color,
        );
    }
    ui.painter()
        .galley(pos2(rect.left() + lead, rect.top()), g, ink);
    if let ProviderRow::Account { id, .. } = row {
        let name = text.clone();
        let resp = ui.interact(
            rect,
            ui.scope_id().with(("account-line", id)),
            Sense::hover(),
        );
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &name));
        account_note(ui, p, id);
        return;
    }
    // Test results are said under the status line.
    if let Some(test) = p.s.key_tests.get(row.id()) {
        let (line, ink) = match test {
            KeyTest::Testing => return,
            KeyTest::Done {
                check: KeyCheck::Works,
                ..
            } => return,
            KeyTest::Done { message, .. } => (message.clone(), c.warning),
            KeyTest::Failed(m) => (m.clone(), c.error),
        };
        super::text(ui, &line, Type::Small, ink, 420.0);
    }
}

/// The row grown to take a key: a secret field with `eye`, "Save and test", "Cancel", the
/// help line, and the test's state.
fn key_form(
    ui: &mut Ui,
    p: &mut Page,
    provider: &str,
    draft: &str,
    saving: bool,
    error: Option<&str>,
) {
    let look = look(ui);
    let t = look.tokens();
    let testing = matches!(p.s.key_tests.get(provider), Some(KeyTest::Testing));
    ui.horizontal(|ui| {
        ui.add_space(t.space.sp12);
        ui.vertical(|ui| {
            let w = ui.available_width() - t.space.sp12;
            ui.set_width(w);
            let mut key = draft.to_string();
            let name = format!("{} API key", provider_name(provider));
            let mut submit = false;
            ui.horizontal(|ui| {
                ui.allocate_ui(vec2((w - 200.0).max(160.0), look.size.input), |ui| {
                    let r = ui.add(
                        TextField::new(&mut key, name.as_str())
                            .secret()
                            .error(error),
                    );
                    submit = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
                if ui
                    .add(
                        Button::new("Save and test")
                            .primary()
                            .small()
                            .loading(saving || testing),
                    )
                    .clicked()
                {
                    submit = true;
                }
                if ui.add(Button::new("Cancel").ghost().small()).clicked() {
                    p.send(SettingsAction::CancelKey);
                }
            });
            if key != draft {
                p.send(SettingsAction::KeyDraft(ApiKey::new(key)));
            }
            if submit {
                p.send(SettingsAction::SaveKey);
            }
            ui.horizontal(|ui| {
                small(ui, key_help(ui.ctx(), p.s));
            });
            if testing {
                ui.horizontal(|ui| {
                    ui.add(Spinner::row());
                    small(ui, "Testing…");
                });
            }
            ui.add_space(t.space.sp8);
        });
    });
}

/// The open "Add an OpenAI-compatible server" row: a name, the address, an optional key.
fn server_form(ui: &mut Ui, p: &mut Page) {
    let Some(d) = p.s.server_draft.clone() else {
        return;
    };
    let look = look(ui);
    let t = look.tokens();
    Card::new().padded().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = t.space.sp8;
        let mut name = d.name.clone();
        if d.new {
            ui.add(
                TextField::new(&mut name, "Name")
                    .labelled()
                    .placeholder("lab"),
            );
        } else {
            super::text(ui, &d.name, Type::UiMedium, look.colors().text, 300.0);
        }
        let mut address = d.address.clone();
        ui.add(
            TextField::new(&mut address, "Address")
                .labelled()
                .placeholder("http://10.0.0.5:8000/v1"),
        );
        let mut key = d.key.expose().to_string();
        ui.add(
            TextField::new(&mut key, "API key (optional)")
                .labelled()
                .secret()
                .help(key_help(ui.ctx(), p.s)),
        );
        if let Some(e) = &d.error {
            super::text(
                ui,
                e,
                Type::Small,
                look.colors().error,
                ui.available_width(),
            );
        }
        if name != d.name {
            p.send(SettingsAction::Draft(Draft::ServerName, name));
        }
        if address != d.address {
            p.send(SettingsAction::Draft(Draft::ServerAddress, address));
        }
        if key != d.key.expose() {
            p.send(SettingsAction::ServerKey(ApiKey::new(key)));
        }
        ui.horizontal(|ui| {
            let ready = !d.name.trim().is_empty() && !d.address.trim().is_empty();
            if ui
                .add(
                    Button::new("Save")
                        .primary()
                        .small()
                        .enabled(ready)
                        .loading(d.saving),
                )
                .clicked()
            {
                p.send(SettingsAction::SaveServer);
            }
            if ui.add(Button::new("Cancel").ghost().small()).clicked() {
                p.send(SettingsAction::CancelServer);
            }
        });
    });
}
