//! Settings › Providers (ui-spec.md 6.4, mockups/settings-providers.html): the "Use your
//! ChatGPT plan" card until ChatGPT has been signed in to, a row per provider with where
//! its key comes from (or, for a ChatGPT account, who is signed in), the open row that
//! takes a new key, Ollama when it runs, the custom servers, the defaults, and the line
//! about config.toml.
//!
//! Keys go through secret fields: drawn as dots, never logged, never in a tooltip. A
//! ChatGPT account shows who is signed in, never a token.

use super::{Page, gap, lit, rows_of, small, subheading, table_card};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{self, Button, Card, Chip, Spinner, TextField};
use egui::{Align, Color32, Layout, Sense, Ui, pos2, vec2};
use low_types::KeyCheck;
use low_types::{AccountInfo, SignInState};
use low_view::app::settings::{
    Draft, KeyFrom, KeyTest, ProviderRow, Section, SettingsAction, provider_name,
};
use low_view::app::{ApiKey, chatgpt};
use std::path::PathBuf;

/// A provider row's height (6.4).
const ROW_H: f32 = 52.0;
/// The help line under a key field.
pub const KEY_HELP: &str = "Stored in the system keychain. Never written to config.toml.";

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
            lit(ui, p.lit(&id), |ui| {
                widgets::group(ui, &name, |ui| provider_row(ui, p, row))
            });
        }
    });
    gap(ui);
    if p.s.account_draft.is_some() {
        account_form(ui, p);
        gap(ui);
    } else if ui
        .add(Button::new(chatgpt::ADD_ACCOUNT).icon(Icon::Plus))
        .clicked()
    {
        p.send(SettingsAction::AddAccount);
    }
    gap(ui);
    if p.s.server_draft.is_some() {
        server_form(ui, p);
        gap(ui);
    } else if ui
        .add(Button::new("Add an OpenAI-compatible server").icon(Icon::Plus))
        .clicked()
    {
        p.send(SettingsAction::AddServer);
    }
    gap(ui);
    subheading(ui, "Defaults");
    table_card(
        ui,
        p,
        rows_of(Section::Providers, &["default_model", "default_effort"]),
    );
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

/// One provider: its name, its status line with a glyph, and its actions at the right.
fn provider_row(ui: &mut Ui, p: &mut Page, row: &ProviderRow) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let editing =
        p.s.key_edit
            .as_ref()
            .filter(|e| e.provider == row.id())
            .cloned();
    ui.allocate_ui_with_layout(vec2(w, ROW_H), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(ROW_H);
        ui.add_space(t.space.sp12);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = t.space.sp2;
            ui.horizontal(|ui| {
                super::text(ui, &row.name(), Type::UiMedium, c.text, 200.0);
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
            });
            status_line(ui, p, row);
        });
        // The actions at the right, in reading order.
        widgets::trailing(ui, ("provider", row.id()), |ui| {
            if editing.is_some() {
                return;
            }
            let id = row.id().to_string();
            match row {
                ProviderRow::Account { account, .. } => account_actions(ui, p, &id, account),
                ProviderRow::Keyed { from, .. } => match from {
                    KeyFrom::Keychain | KeyFrom::File => {
                        test_button(ui, p, &id);
                        if ui.add(Button::new("Replace").small()).clicked() {
                            p.send(SettingsAction::EditKey(id.clone()));
                        }
                        if ui
                            .add(Button::new("Remove").ghost().danger().small())
                            .clicked()
                        {
                            p.send(SettingsAction::RemoveKey(id.clone()));
                        }
                    }
                    KeyFrom::Env(_) => test_button(ui, p, &id),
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
            ui.add_space(t.space.sp12);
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
fn account_note(ui: &mut Ui, p: &Page, id: &str) {
    let c = look(ui).colors();
    if let Some(n) = p.s.account_notes.get(id) {
        let ink = if n.error { c.error } else { c.warning };
        super::text(ui, &n.text, Type::Small, ink, 420.0);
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
                small(ui, KEY_HELP);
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
                .help(KEY_HELP),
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
