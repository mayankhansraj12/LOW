//! Settings › MCP servers (wave 5 plan 1.10): one card per server the host lists.
//!
//! - Line 1: the name (code face), the chips `yours` or `this project` and `stdio` or
//!   `http`, the state's dot and words, and the Enabled toggle.
//! - Line 2: the command line or the URL, cut in the middle.
//! - Line 3: what the state means ([`low_view::app::mcp::detail_line`]).
//! - The Tools disclosure, and the buttons Refresh tools, Set key… or Remove key, and
//!   Show log.
//!
//! "Limits": how many tools, and how many tokens of their descriptions, cloud and local
//! models are offered, and when an idle server stops.
//!
//! The foot says where servers are added and opens config.toml; with no server, the page
//! shows an example table.

use super::{Page, applies_note, gap, rows_of, small, subheading, table_card, text};
use crate::ui::icons::Icon;
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Card, Chip, Disclosure, TextField, Toggle};
use egui::{Align, Layout, Ui};
use low_types::McpServerInfo;
use low_view::app::ApiKey;
use low_view::app::UiAction;
use low_view::app::mcp::{self as m, Dot, McpAction};
use std::path::PathBuf;

pub use m::{EMPTY, INTRO};

/// The longest a command line or URL is shown.
const TARGET_MAX: usize = 72;

fn send(p: &mut Page, a: McpAction) {
    p.out.push(UiAction::Mcp(a));
}

pub fn show(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let c = look.colors();
    let w = ui.available_width();
    text(ui, INTRO, Type::Ui, c.text_muted, w);
    ui.add_space(look.tokens().space.sp16);
    if let Some(e) = &p.model.mcp.error {
        text(ui, e, Type::Ui, c.error, w);
        gap(ui);
    }
    let servers = p.model.mcp.servers.clone();
    if servers.is_empty() {
        Card::new().show(ui, |ui| {
            let w = ui.available_width();
            text(ui, EMPTY, Type::Ui, c.text_muted, w);
            ui.add_space(look.tokens().space.sp8);
            text(ui, m::EXAMPLE, Type::Code, c.text, w);
        });
    }
    for server in &servers {
        card(ui, p, server);
        ui.add_space(look.tokens().space.sp8);
    }
    gap(ui);
    subheading(ui, low_view::words::LIMITS);
    let limits = rows_of(
        low_view::app::settings::Section::Mcp,
        &[
            "mcp.max_tools_full",
            "mcp.max_tokens_full",
            "mcp.max_tools_lean",
            "mcp.max_tokens_lean",
            "mcp.idle_minutes",
        ],
    );
    table_card(ui, p, limits.iter().copied());
    applies_note(ui, &limits);
    gap(ui);
    small(ui, m::FOOT);
    ui.horizontal(|ui| {
        if ui
            .add(Button::new("Open config.toml").ghost().icon(Icon::External))
            .clicked()
        {
            let file = PathBuf::from(&p.s.facts.config_file);
            p.out.push(UiAction::Settings(
                low_view::app::settings::SettingsAction::Reveal(file),
            ));
        }
        small(ui, &format!("See {}.", m::DOCS));
    });
}

fn card(ui: &mut Ui, p: &mut Page, s: &McpServerInfo) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let mcp = &p.model.mcp;
    let refreshing = mcp.refreshing.contains(&s.name);
    let editing = mcp
        .key_edit
        .as_ref()
        .filter(|e| e.server == s.name)
        .map(|e| e.draft.expose().to_string());
    let failed = mcp
        .failed
        .as_ref()
        .filter(|(n, _)| *n == s.name)
        .map(|(_, e)| e.clone());
    let mut tools_open = mcp.open_tools.contains(&s.name);
    let log_open = mcp.open_log.contains(&s.name);
    Card::new().show(ui, |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            text(ui, &s.name, Type::Code, c.text_strong, 0.0_f32.max(160.0));
            let [scope, transport] = m::chips(s);
            ui.add(Chip::new(scope).quiet());
            ui.add(Chip::new(transport).quiet());
            let words = m::state_words(s.state);
            let chip = Chip::new(words);
            let chip = match m::state_dot(s.state) {
                Dot::Ok => chip.ok(),
                Dot::Warn => chip.warn(),
                Dot::Error => chip.kind(crate::ui::widgets::chip::ChipKind::Err),
                Dot::Busy => chip.kind(crate::ui::widgets::chip::ChipKind::Accent),
                Dot::Off => chip.quiet(),
            };
            ui.add(chip);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut on = s.enabled;
                let can = !matches!(
                    s.state,
                    low_types::McpState::Shadowed | low_types::McpState::NeedsTrust
                );
                if ui
                    .add(Toggle::new(&mut on, "Enabled").enabled(can))
                    .changed()
                {
                    send(
                        p,
                        McpAction::SetEnabled {
                            server: s.name.clone(),
                            on,
                        },
                    );
                }
            });
        });
        text(
            ui,
            &m::cut_middle(&s.target, TARGET_MAX),
            Type::Code,
            c.text_muted,
            w,
        );
        text(ui, &m::detail_line(s), Type::Ui, c.text, w);
        if let Some(e) = &failed {
            text(ui, e, Type::Small, c.error, w);
        }
        if !s.tools.is_empty() {
            let label = format!("Tools ({})", s.tools.len());
            let (_, _) = Disclosure::new(label, &mut tools_open).show(ui, |ui| {
                for tool in &s.tools {
                    let w = ui.available_width();
                    ui.horizontal(|ui| {
                        text(ui, &tool.name, Type::Code, c.text, 0.0_f32.max(180.0));
                        small(ui, &m::tool_status(tool));
                    });
                    if let Some(d) = &tool.description {
                        text(ui, d, Type::Small, c.text_muted, w);
                    }
                    let hints = m::hint_words(tool);
                    if !hints.is_empty() {
                        ui.horizontal(|ui| {
                            for h in &hints {
                                ui.add(Chip::new(h.as_str()).quiet());
                            }
                        });
                    }
                    ui.add_space(t.space.sp4);
                }
            });
            if tools_open != mcp.open_tools.contains(&s.name) {
                send(p, McpAction::ToggleTools(s.name.clone()));
            }
        }
        if let Some(draft) = editing {
            key_field(ui, p, &s.name, &draft);
        }
        ui.horizontal(|ui| {
            let usable = !matches!(
                s.state,
                low_types::McpState::Shadowed
                    | low_types::McpState::NeedsTrust
                    | low_types::McpState::Disabled
            );
            let refresh = Button::new("Refresh tools").small().loading(refreshing);
            let refresh = if usable {
                refresh
            } else {
                refresh.disabled("Turn it on, or trust the project, first")
            };
            if ui.add(refresh).clicked() {
                send(p, McpAction::Refresh(s.name.clone()));
            }
            if m::has_saved_key(s) {
                if ui.add(Button::new("Remove key").small().ghost()).clicked() {
                    send(p, McpAction::RemoveKey(s.name.clone()));
                }
            } else if ui.add(Button::new("Set key…").small().ghost()).clicked() {
                send(p, McpAction::EditKey(s.name.clone()));
            }
            if !s.log.is_empty() {
                let label = if log_open { "Hide log" } else { "Show log" };
                if ui.add(Button::new(label).small().ghost()).clicked() {
                    send(p, McpAction::ToggleLog(s.name.clone()));
                }
            }
        });
        if log_open && !s.log.is_empty() {
            let w = ui.available_width();
            text(ui, &s.log.join("\n"), Type::Code, c.text_muted, w);
        }
    });
}

/// The open Set key… field.
fn key_field(ui: &mut Ui, p: &mut Page, server: &str, draft: &str) {
    let look = look(ui);
    let mut key = draft.to_string();
    let name = format!("Key for {server}");
    let mut submit = false;
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 180.0).max(160.0);
        ui.allocate_ui(egui::vec2(w, look.size.input), |ui| {
            let r = ui.add(TextField::new(&mut key, name.as_str()).secret());
            submit = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        if ui.add(Button::new("Save").primary().small()).clicked() {
            submit = true;
        }
        if ui.add(Button::new("Cancel").ghost().small()).clicked() {
            send(p, McpAction::CancelKey);
        }
    });
    if key != draft {
        send(p, McpAction::KeyDraft(ApiKey::new(key)));
    }
    if submit {
        send(p, McpAction::SaveKey);
    }
    small(
        ui,
        "Kept in the keychain (or credentials.toml), and sent only to this server's address.",
    );
}
