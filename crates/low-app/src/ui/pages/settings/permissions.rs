//! Settings › Permissions (ui-spec.md 6.4): the default mode as radio cards, the rule
//! cards (each rule checked by the engine's parser before it is added; one that does not
//! parse leaves the field in its error state with the parser's message), the folders LOW
//! may also write to, and what is always protected.

use super::{Page, gap, lit, small, subheading, table_row};
use crate::ui::icons::Icon;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{Button, Card, IconButton, RadioCard, SettingsRow, TextField};
use egui::{Align, Key, Layout, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use low_view::app::settings::{
    AUTO_MODE_NOTE, Draft, MODES, PROTECTED, RULE_PLACEHOLDER, RULES_HELP, SANDBOX_APPLIES,
    SettingsAction, row_by_id,
};

/// The sandbox's status in a line: its state, and why when it is not verified.
pub fn sandbox_line(status: Option<&low_types::SandboxStatus>) -> String {
    use low_types::SandboxState as S;
    let Some(s) = status else {
        return "Not checked yet".into();
    };
    let state = match s.state {
        S::Off => "Off",
        S::Checking => "Checking",
        S::Verified => "Verified",
        S::Failed => "The check failed",
        S::Unavailable => "Not available on this computer",
    };
    match &s.reason {
        Some(reason) => format!("{state}. {reason}"),
        None => state.to_string(),
    }
}

/// A rule's row height (6.4).
const RULE_H: f32 = 32.0;

/// The rule lists, with their cards' titles.
pub const LISTS: [(&str, &str); 3] = [
    ("permissions.allow", "Allow"),
    ("permissions.ask", "Ask first"),
    ("permissions.deny", "Deny"),
];

pub fn show(ui: &mut Ui, p: &mut Page) {
    let t = look(ui).tokens();
    subheading(ui, "Default mode");
    lit(ui, p.lit("permissions.default_mode"), |ui| {
        let row = row_by_id("permissions.default_mode").expect("a row");
        let before = p.s.choice_index(row).unwrap_or(1);
        let mut i = before;
        let cards = MODES
            .iter()
            .map(|m| RadioCard::new(m.label, m.detail.unwrap_or("")))
            .collect();
        let r = ui.add(RadioCard::group("Default mode", &mut i, cards));
        if (r.changed() || i != before)
            && let Some(m) = MODES.get(i)
        {
            p.set("permissions.default_mode", m.value.json());
        }
    });
    ui.add_space(t.space.sp6);
    small(ui, AUTO_MODE_NOTE);
    gap(ui);
    subheading(ui, "Sandbox");
    Card::new().show(ui, |ui| {
        table_row(ui, p, row_by_id("sandbox.enabled").expect("a row"));
        Card::separator(ui);
        table_row(ui, p, row_by_id("sandbox.network").expect("a row"));
        Card::separator(ui);
        lit(ui, p.lit("sandbox.status"), |ui| {
            let line = sandbox_line(p.s.facts.sandbox.as_ref());
            SettingsRow::new("Sandbox status")
                .description(&line)
                .show(ui, |ui| {
                    let checking = p.s.checking_sandbox;
                    let label = if checking {
                        "Checking…"
                    } else {
                        "Check again"
                    };
                    let b = ui.add_enabled(!checking, Button::new(label).small());
                    if b.clicked() {
                        p.send(SettingsAction::CheckSandbox);
                    }
                });
        });
    });
    ui.add_space(t.space.sp6);
    small(ui, SANDBOX_APPLIES);
    gap(ui);
    subheading(ui, "Rules");
    small(ui, RULES_HELP);
    ui.add_space(t.space.sp8);
    for (list, title) in LISTS {
        lit(ui, p.lit(list), |ui| rule_card(ui, p, list, title));
        ui.add_space(t.space.sp8);
    }
    gap(ui);
    subheading(ui, "Folders LOW may also write to");
    lit(ui, p.lit("permissions.add_dirs"), |ui| {
        Card::new().show(ui, |ui| {
            for dir in p.s.list("permissions.add_dirs") {
                if list_row(ui, &dir, Type::CodeSmall, &format!("Remove {dir}")) {
                    p.send(SettingsAction::RemoveFolder(dir.clone()));
                }
                Card::separator(ui);
            }
            ui.horizontal(|ui| {
                ui.add_space(t.space.sp12);
                if ui.add(Button::new("Add a folder…").small()).clicked() {
                    p.send(SettingsAction::AddFolder);
                }
            });
            ui.add_space(t.space.sp8);
        });
    });
    gap(ui);
    subheading(ui, "Always protected");
    lit(ui, p.lit("permissions.protected"), |ui| {
        Card::new().padded().show(ui, |ui| {
            super::text(
                ui,
                PROTECTED,
                Type::Ui,
                look(ui).colors().text,
                ui.available_width(),
            );
        });
    });
}

/// A row of a list: its text, and a small `trash` button at the right; true when the
/// button was pressed.
pub fn list_row(ui: &mut Ui, text: &str, ty: Type, remove: &str) -> bool {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, RULE_H), Sense::hover());
    let label = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    let g = look.layout(ui.ctx(), text, ty, c.text, Fit::Truncate(w - 60.0));
    ui.painter().galley(
        pos2(
            rect.left() + t.space.sp12,
            rect.center().y - g.size().y / 2.0,
        ),
        g,
        c.text,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(t.space.sp8, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    child
        .add(IconButton::new(Icon::Trash, remove).small())
        .clicked()
}

/// A rule card: its rules, then a field and "Add".
fn rule_card(ui: &mut Ui, p: &mut Page, list: &str, title: &str) {
    let look = look(ui);
    let t = look.tokens();
    Card::new().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(t.space.sp12);
            super::text(ui, title, Type::UiMedium, look.colors().text, 300.0);
        });
        ui.add_space(t.space.sp4);
        for rule in p.s.list(list) {
            Card::separator(ui);
            if list_row(ui, &rule, Type::CodeSmall, &format!("Remove {rule}")) {
                p.send(SettingsAction::RemoveRule {
                    list: list.to_string(),
                    rule: rule.clone(),
                });
            }
        }
        Card::separator(ui);
        ui.add_space(t.space.sp8);
        let field = Draft::Rule(list.to_string());
        let before = p.s.draft(&field).to_string();
        let mut text = before.clone();
        let error = p.s.row_errors.get(list).cloned();
        let mut add = false;
        ui.horizontal_top(|ui| {
            ui.add_space(t.space.sp12);
            let w = ui.available_width() - t.space.sp12 - 72.0;
            ui.allocate_ui(vec2(w, look.size.input), |ui| {
                let r = ui.add(
                    TextField::new(&mut text, format!("New rule for {title}"))
                        .placeholder(RULE_PLACEHOLDER)
                        .error(error.as_deref()),
                );
                add = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
            if ui.add(Button::new("Add").small()).clicked() {
                add = true;
            }
        });
        ui.add_space(t.space.sp8);
        if text != before {
            p.send(SettingsAction::Draft(field, text));
        }
        if add {
            p.send(SettingsAction::AddRule(list.to_string()));
        }
    });
}
