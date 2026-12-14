//! Settings › Permissions (ui-spec.md 6.4): the default mode as radio cards, the rule
//! cards (each rule checked by the engine's parser before it is added; one that does not
//! parse leaves the field in its error state with the parser's message), the folders LOW
//! may also write to, "Allow everything" with "Forget confirmations" (asked first, off
//! while no project is confirmed), and what is always protected.

use super::{Page, applies_note, gap, lit, small, subheading, table_row};
use crate::ui::icons::Icon;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{Button, Card, Disclosure, IconButton, RadioCard, SettingsRow, TextField};
use egui::{Align, Key, Layout, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use low_view::app::UiAction;
use low_view::app::permissions::PermissionsAction;
use low_view::app::settings::{
    ALLOW_SETS, AUTO_MODE_NOTE, Draft, MODES, Os, PROTECTED, RULE_PLACEHOLDER, RULES_HELP,
    SettingsAction, row_by_id, sets_with,
};
use low_view::words;

/// The id search knows "Allow everything" by (the Mac's too).
pub const ALLOW_EVERYTHING_ROW: &str = "permissions.allow_all";

/// How many projects have their Allow everything confirmation, as the shell last read it
/// (`Host::acks_count`): kept in the context's data, as the page has no host of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Acks {
    /// `None` until the shell has read it.
    pub count: Option<u32>,
}

impl Acks {
    fn id() -> egui::Id {
        egui::Id::unique("low-settings-acks")
    }

    pub fn of(ctx: &egui::Context) -> Acks {
        ctx.data(|d| d.get_temp(Self::id())).unwrap_or_default()
    }

    pub fn put(ctx: &egui::Context, a: Acks) {
        ctx.data_mut(|d| d.insert_temp(Self::id(), a));
    }
}

/// "Confirmed in 3 projects", "Confirmed in 1 project", "Not confirmed in any project".
pub fn acks_words(n: u32) -> String {
    match n {
        0 => words::NOT_CONFIRMED.into(),
        1 => words::CONFIRMED_IN_ONE.into(),
        n => words::fill(words::CONFIRMED_IN, &[("n", &n.to_string())]),
    }
}

/// The sandbox's status in a line: its state, what it is and when it was checked, and why
/// when it is not verified.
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
    let mut parts = vec![state.to_string()];
    if s.state == S::Verified
        && let Some(d) = &s.detail
    {
        parts.push(d.clone());
    }
    if let Some(c) = &s.checked
        && matches!(s.state, S::Verified | S::Failed)
    {
        parts.push(format!("checked {c}"));
    }
    let mut line = parts.join(" · ");
    for extra in [&s.reason, &s.remedy].into_iter().flatten() {
        if s.state != S::Off {
            line.push_str(". ");
            line.push_str(extra.trim_end_matches('.'));
        }
    }
    line
}

/// The probes under "Details", one line each: `Passed · write_outside_refused`.
pub fn probe_lines(status: Option<&low_types::SandboxStatus>) -> Vec<String> {
    status
        .map(|s| {
            s.probes
                .iter()
                .map(|p| {
                    let mut l = format!("{} · {}", if p.ok { "Passed" } else { "Failed" }, p.name);
                    if let Some(d) = &p.detail {
                        l.push_str(&format!(" ({d})"));
                    }
                    l
                })
                .collect()
        })
        .unwrap_or_default()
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
        allow_sets(ui, p);
        Card::separator(ui);
        table_row(ui, p, super::row("sandbox.allow_domains"));
        Card::separator(ui);
        lit(ui, p.lit("sandbox.status"), |ui| {
            let line = sandbox_line(p.s.facts.sandbox.as_ref());
            SettingsRow::new("Sandbox status").show(ui, |ui| {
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
            // The status as its own line, so a screen reader reads it too; then the
            // allowlist, the readers and, on Windows, that there is no sandbox.
            let lines = std::iter::once(line).chain(p.s.sandbox_lines(Os::current()));
            for line in lines {
                ui.horizontal(|ui| {
                    ui.add_space(t.space.sp12);
                    let w = ui.available_width() - t.space.sp12;
                    super::text(ui, &line, Type::Small, look(ui).colors().text_muted, w);
                });
            }
            ui.add_space(t.space.sp8);
            let probes = probe_lines(p.s.facts.sandbox.as_ref());
            if !probes.is_empty() {
                let id = egui::Id::unique("settings-sandbox-probes");
                let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                ui.horizontal(|ui| {
                    ui.add_space(t.space.sp12);
                    ui.vertical(|ui| {
                        Disclosure::new("Details", &mut open).show(ui, |ui| {
                            let w = ui.available_width();
                            let c = look(ui).colors();
                            for line in &probes {
                                super::text(ui, line, Type::Small, c.text_muted, w);
                            }
                        });
                    });
                });
                ui.data_mut(|d| d.insert_temp(id, open));
                ui.add_space(t.space.sp8);
            }
        });
    });
    applies_note(
        ui,
        &[
            row_by_id("sandbox.enabled").expect("a row"),
            row_by_id("sandbox.network").expect("a row"),
            super::row("sandbox.allow_sets"),
            super::row("sandbox.allow_domains"),
        ],
    );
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
    allow_everything(ui, p);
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

/// The allowlist's sets (`[sandbox] allow_sets`, plan-windows-shell 2.5): the row's
/// label and detail, then a switch a set with its domains (and GitHub's note). The list is
/// written whole, in the sets' order.
fn allow_sets(ui: &mut Ui, p: &mut Page) {
    let row = super::row("sandbox.allow_sets");
    lit(ui, p.lit(row.id), |ui| {
        let mut r = SettingsRow::new(row.label);
        if let Some(d) = row.detail {
            r = r.description(d);
        }
        r.show(ui, |_| ());
        for set in ALLOW_SETS {
            let mut on = p.s.set_is_on(set.name);
            let line = set.line();
            let changed = SettingsRow::new(set.label)
                .description(line.as_str())
                .toggle(ui, &mut on)
                .changed();
            if changed {
                let list = sets_with(&p.s.list("sandbox.allow_sets"), set.name, on);
                p.set("sandbox.allow_sets", serde_json::Value::from(list));
            }
        }
    });
}

/// "Allow everything": how many projects are confirmed, and "Forget confirmations", which
/// asks first and is off while none is.
fn allow_everything(ui: &mut Ui, p: &mut Page) {
    use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome};
    subheading(ui, words::ALLOW_EVERYTHING);
    let ctx = ui.ctx().clone();
    let count = Acks::of(&ctx).count;
    let forgetting = p.model.permissions.forgetting;
    let error = p.model.permissions.error.clone();
    let ask_id = egui::Id::unique("low-settings-forget");
    lit(ui, p.lit(ALLOW_EVERYTHING_ROW), |ui| {
        Card::new().show(ui, |ui| {
            let label = count.map_or_else(|| words::ALLOW_EVERYTHING.to_string(), acks_words);
            let none = (count == Some(0)).then_some(words::NO_PROJECT_CONFIRMED);
            // Off, without a reason, until the count is known.
            let unknown = count.is_none();
            let clicked = SettingsRow::new(label.as_str())
                .description(words::FORGET_DETAIL)
                .show(ui, |ui| {
                    let b = Button::new(words::FORGET_CONFIRMATIONS)
                        .small()
                        .loading(forgetting);
                    let b = match none {
                        Some(why) => b.disabled(why),
                        None => b,
                    };
                    ui.add_enabled(!unknown, b).clicked()
                });
            if clicked && !forgetting && !unknown && none.is_none() {
                ctx.data_mut(|d| d.insert_temp(ask_id, true));
            }
            if let Some(e) = &error {
                let t = look(ui).tokens();
                ui.horizontal(|ui| {
                    ui.add_space(t.space.sp12);
                    let w = ui.available_width() - t.space.sp12;
                    super::text(ui, e, Type::Small, look(ui).colors().error, w);
                });
                ui.add_space(t.space.sp8);
            }
        });
    });
    if ctx.data(|d| d.get_temp::<bool>(ask_id)).unwrap_or(false) {
        match Dialog::new("low-forget-acks", words::FORGET_QUESTION)
            .text(words::FORGET_DETAIL)
            .destructive()
            .action(DialogAction::cancel("Cancel"))
            .action(DialogAction::main(words::FORGET_CONFIRMATIONS))
            .show(&ctx, |_| ())
        {
            Some(DialogOutcome::Action(1)) => {
                ctx.data_mut(|d| d.remove::<bool>(ask_id));
                p.out.push(UiAction::Permissions(PermissionsAction::Forget));
            }
            Some(_) => ctx.data_mut(|d| d.remove::<bool>(ask_id)),
            None => {}
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{ProbeResult, SandboxKind, SandboxState, SandboxStatus};

    #[test]
    fn the_status_line_and_the_probes_read_as_the_check_found() {
        assert_eq!(sandbox_line(None), "Not checked yet");
        let mut s = SandboxStatus {
            kind: SandboxKind::Seatbelt,
            state: SandboxState::Verified,
            enabled: true,
            detail: Some("macOS 27.2.1 · /usr/bin/sandbox-exec".into()),
            checked: Some("2026-11-29 00:30".into()),
            probes: vec![
                ProbeResult {
                    name: "runs".into(),
                    ok: true,
                    detail: None,
                },
                ProbeResult {
                    name: "network_refused".into(),
                    ok: false,
                    detail: Some("connected to 127.0.0.1".into()),
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            sandbox_line(Some(&s)),
            "Verified · macOS 27.2.1 · /usr/bin/sandbox-exec · checked 2026-11-29 00:30"
        );
        assert_eq!(
            probe_lines(Some(&s)),
            [
                "Passed · runs",
                "Failed · network_refused (connected to 127.0.0.1)"
            ]
        );
        s.state = SandboxState::Failed;
        s.reason = Some("The check failed: network_refused.".into());
        s.remedy = Some("Commands are not run.".into());
        assert_eq!(
            sandbox_line(Some(&s)),
            "The check failed · checked 2026-11-29 00:30. The check failed: network_refused. Commands are not run"
        );
        s.state = SandboxState::Off;
        assert_eq!(sandbox_line(Some(&s)), "Off");
    }
}
