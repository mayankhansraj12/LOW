//! The Agents tab's "Background commands" (plan-windows-shell 2.3; owner decision 8): the
//! detail of a selected command and its foot, and the section's own foot.
//!
//! ```text
//! | v Background commands · 2 running                                |  the section
//! | |-@ Start the dev server                                      b1 |
//! | |   running · 3:12 · 42 lines · npm run dev                      |
//! | '-v npm test                                                  b2 |
//! |-----------------------------------------------------------------|
//! | @ Start the dev server                                           |  the detail
//! | Command  npm run dev                                             |
//! | Status   running · 3:12 · 42 lines                               |
//! | Output   (its last lines, after Show output)                     |
//! |-----------------------------------------------------------------|
//! | [Stop]           Show output  Show in chat  Copy command  Open log |  the foot
//! ```
//!
//! Rows and words are `low_view::procs`'. The output is read from the command's log in
//! process (`low_view::procs::read_tail`) when Show output is chosen, and again only when
//! an update changed its counters: a quiet command reads nothing and draws nothing.

use super::agents::{fact_row, mark, reveal_words, section};
use super::{InspectorAction, text};
use crate::ui::a11y;
use crate::ui::icons;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{Button, Menu, MenuEntry, MenuItem, painter, trailing};
use egui::{Align, Layout, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::Op;
use low_view::AppState;
use low_view::procs::{self as model, ProcAction, ProcDetail};
use low_view::words;
use std::path::Path;

/// The detail's "Command" head. Not in `words.rs` yet.
pub const COMMAND: &str = "Command";
/// Show output's button once the output shows. Not in `words.rs` yet.
pub const HIDE_OUTPUT: &str = "Hide output";
/// In place of the output while the command printed nothing. Not in `words.rs` yet.
pub const NO_OUTPUT: &str = "No output yet.";
/// Its log could not be read. Not in `words.rs` yet.
pub const OUTPUT_UNREADABLE: &str = "Could not read the output: {reason}";
/// What is said once a command is stopped (as "Stopped" of a sub-agent).
const STOPPED_SAID: &str = "Stopped";

/// The most lines of output the detail shows; the rest is in its log.
const OUTPUT_LINES: usize = 200;

/// What the section keeps between frames for one session.
#[derive(Debug, Default)]
pub struct ProcsUi {
    /// The command whose output shows, and what was read of it.
    output: Option<Output>,
}

/// The output read of one command.
#[derive(Debug)]
struct Output {
    id: String,
    /// Its counters when it was read: (lines, bytes). `None`: not read yet.
    seen: Option<(u64, u64)>,
    /// Its last lines, or why they could not be read.
    text: Result<String, String>,
}

impl ProcsUi {
    /// Show the output of `id` (Show output, `O`, a double-click on its row, its start
    /// card's Show output).
    pub fn show_output(&mut self, id: &str) {
        if self.shown() != Some(id) {
            self.output = Some(Output {
                id: id.to_string(),
                seen: None,
                text: Ok(String::new()),
            });
        }
    }

    /// Show it, or stop showing it.
    pub fn toggle_output(&mut self, id: &str) {
        if self.shown() == Some(id) {
            self.output = None;
        } else {
            self.show_output(id);
        }
    }

    /// The command whose output shows.
    pub fn shown(&self) -> Option<&str> {
        self.output.as_ref().map(|o| o.id.as_str())
    }

    /// Read the shown output again when its command's counters changed since.
    fn refresh(&mut self, state: &AppState) {
        let Some(o) = self.output.as_mut() else {
            return;
        };
        let Some(node) = state.process(&o.id) else {
            self.output = None;
            return;
        };
        let now = (node.lines, node.bytes);
        if o.seen == Some(now) {
            return;
        }
        o.seen = Some(now);
        o.text = match &node.log {
            None => Ok(String::new()),
            Some(log) => model::read_tail(Path::new(log), model::OUTPUT_MAX)
                .map(|t| model::tail(&t, OUTPUT_LINES).0)
                .map_err(|e| e.to_string()),
        };
    }
}

/// "Stop": the op, and "Stopped" said. No confirmation, as "Stop this sub-agent".
pub fn stop(ui: &Ui, id: &str, out: &mut Vec<InspectorAction>) {
    out.push(InspectorAction::Op(Op::StopProcess { id: id.to_string() }));
    a11y::announce(ui.ctx(), STOPPED_SAID, a11y::Urgency::AtOnce);
}

/// "Stop all": every command that runs; "Stopped 2 background commands." said.
pub fn stop_all(ui: &Ui, state: &AppState, out: &mut Vec<InspectorAction>) {
    let ids: Vec<String> = state
        .processes
        .iter()
        .filter(|p| p.running())
        .map(|p| p.id.clone())
        .collect();
    for id in &ids {
        out.push(InspectorAction::Op(Op::StopProcess { id: id.clone() }));
    }
    if let Some(said) = model::stopped_words(ids.len()) {
        a11y::announce(ui.ctx(), &said, a11y::Urgency::AtOnce);
    }
}

/// An action on a command, from its foot or its key.
pub fn act(
    ui: &Ui,
    st: &mut ProcsUi,
    d: &ProcDetail,
    a: ProcAction,
    state: &AppState,
    out: &mut Vec<InspectorAction>,
) {
    match a {
        ProcAction::Stop => stop(ui, &d.id, out),
        ProcAction::StopAll => stop_all(ui, state, out),
        ProcAction::ShowOutput => st.toggle_output(&d.id),
        ProcAction::ShowInChat => out.extend(d.cell.map(InspectorAction::ShowInChat)),
        ProcAction::CopyCommand => out.push(InspectorAction::Copy(d.command.clone())),
        ProcAction::OpenLog => out.extend(d.log.clone().map(InspectorAction::OpenLog)),
    }
    ui.ctx().request_repaint();
}

/// The selected command's detail, scrolling, and the foot under it: one group, named by
/// the command, so its buttons are read as its own.
pub fn detail_part(
    ui: &mut Ui,
    state: &AppState,
    st: &mut ProcsUi,
    d: &ProcDetail,
    foot_h: f32,
    out: &mut Vec<InspectorAction>,
) {
    st.refresh(state);
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let r = ui.max_rect();
    let body_r = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - foot_h));
    let foot_r = Rect::from_min_max(pos2(r.left(), body_r.bottom()), r.max);
    let hair = Stroke::new(t.stroke.hairline, c.border_subtle);
    ui.painter().hline(
        body_r.x_range(),
        body_r.top() + t.stroke.hairline / 2.0,
        hair,
    );
    ui.painter().hline(
        foot_r.x_range(),
        foot_r.top() + t.stroke.hairline / 2.0,
        hair,
    );
    let mut body = ui.new_child(
        UiBuilder::new()
            .max_rect(body_r)
            .id_salt("procs-detail-body"),
    );
    crate::ui::widgets::scroll::show(
        &mut body,
        crate::ui::widgets::scroll::vertical("inspector-procs-detail"),
        |ui| {
            let pad = t.space.sp12;
            ui.add_space(pad);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - pad).max(0.0));
                    ui.spacing_mut().item_spacing.y = 0.0;
                    detail_body(ui, st, d);
                });
            });
            ui.add_space(pad);
        },
    );
    let mut foot = ui.new_child(
        UiBuilder::new()
            .max_rect(foot_r.shrink2(vec2(t.space.sp12, 0.0)))
            .id_salt("procs-foot")
            .layout(Layout::left_to_right(Align::Center)),
    );
    foot_buttons(&mut foot, state, st, d, out);
}

/// Its glyph and title, the command, its facts, and its output when shown.
fn detail_body(ui: &mut Ui, st: &ProcsUi, d: &ProcDetail) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let size = t.size.fixed.status_glyph;
    // A label in the interface's type; a command, which is its own title, in mono.
    let labelled = d.title != d.command;
    let ty = if labelled {
        Type::UiStrong
    } else {
        Type::CodeSmall
    };
    let tx = size + t.space.sp8;
    let g = look.layout(
        ui.ctx(),
        &d.title,
        ty,
        c.text_strong,
        Fit::Wrap((w - tx).max(40.0)),
    );
    let line = look.line(ty);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y.max(line)), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let (m, ink) = mark(d.glyph, &c);
        icons::paint(
            &p,
            m,
            pos2(rect.left() + size / 2.0, rect.top() + line / 2.0),
            size,
            ink,
        );
        p.galley(pos2(rect.left() + tx, rect.top()), g, c.text_strong);
    }
    let title = d.title.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &title));
    section(ui, COMMAND);
    let code = text(ui, &d.command, Type::CodeSmall, c.text, Fit::Wrap(w));
    let command = d.command.clone();
    code.widget_info(|| WidgetInfo::labeled(Role::Label, true, &command));
    ui.add_space(t.space.sp8);
    for (label, value) in &d.facts {
        fact_row(ui, label, value);
    }
    let Some(o) = st.output.as_ref().filter(|o| o.id == d.id) else {
        return;
    };
    section(ui, model::FACT_OUTPUT);
    match &o.text {
        Ok(out) if out.is_empty() => {
            text(ui, NO_OUTPUT, Type::Small, c.text_muted, Fit::Wrap(w));
        }
        Ok(out) => {
            let max = t.limits.tool_output_lines as f32 * look.line(Type::CodeSmall);
            egui::ScrollArea::both()
                .id_salt(("procs-output", d.id.as_str()))
                .auto_shrink([false, true])
                .max_height(max)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let g = look.layout(ui.ctx(), out, Type::CodeSmall, c.text_muted, Fit::Extend);
                    ui.add(egui::Label::new(g).selectable(true));
                });
        }
        Err(why) => {
            let said = words::fill(OUTPUT_UNREADABLE, &[("reason", why)]);
            text(ui, &said, Type::Small, c.text_muted, Fit::Wrap(w));
        }
    }
}

/// The foot: "Stop" at the left while it runs; "Show output", "Show in chat", "Copy
/// command" and "Open log" at the right, the log's menu with "Reveal in Finder" and
/// "Copy path".
fn foot_buttons(
    ui: &mut Ui,
    state: &AppState,
    st: &mut ProcsUi,
    d: &ProcDetail,
    out: &mut Vec<InspectorAction>,
) {
    let mut chosen = Vec::new();
    if d.actions.contains(&ProcAction::Stop)
        && ui
            .add(Button::new(ProcAction::Stop.label()).small().tooltip("S"))
            .clicked()
    {
        chosen.push(ProcAction::Stop);
    }
    let shown = st.shown() == Some(d.id.as_str());
    trailing(ui, "procs-foot", |ui| {
        for &a in &d.actions {
            let (label, key) = match a {
                ProcAction::Stop | ProcAction::StopAll => continue,
                ProcAction::ShowOutput if shown => (HIDE_OUTPUT, "O"),
                ProcAction::ShowOutput => (a.label(), "O"),
                ProcAction::ShowInChat => (a.label(), "C"),
                ProcAction::CopyCommand => (a.label(), "Y"),
                ProcAction::OpenLog => (a.label(), "L"),
            };
            let resp = ui.add(Button::new(label).small().ghost().tooltip(key));
            if resp.clicked() {
                chosen.push(a);
            }
            if a == ProcAction::OpenLog
                && let Some(log) = &d.log
            {
                let entries = [
                    MenuEntry::from(MenuItem::new(reveal_words(ui.ctx().os()))),
                    MenuItem::new("Copy path").into(),
                ];
                let picked = Menu::new(&entries).context(ui, &resp);
                ui.ctx()
                    .accesskit_node_builder(resp.id, |n| n.clear_has_popup());
                match picked {
                    Some(0) => out.push(InspectorAction::RevealLog(log.clone())),
                    Some(1) => out.push(InspectorAction::Copy(log.clone())),
                    _ => {}
                }
            }
        }
    });
    for a in chosen {
        act(ui, st, d, a, state, out);
    }
}

/// The section's foot while it is selected: "Stop all" when two or more run.
pub fn section_foot(ui: &mut Ui, state: &AppState, out: &mut Vec<InspectorAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let r = ui.max_rect();
    ui.painter().hline(
        r.x_range(),
        r.top() + t.stroke.hairline / 2.0,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    let mut foot = ui.new_child(
        UiBuilder::new()
            .max_rect(r.shrink2(vec2(t.space.sp12, 0.0)))
            .id_salt("procs-section-foot")
            .layout(Layout::left_to_right(Align::Center)),
    );
    if model::section_actions(&state.processes).contains(&ProcAction::StopAll)
        && foot
            .add(Button::new(words::STOP_ALL).small().tooltip("S"))
            .clicked()
    {
        stop_all(&foot, state, out);
    }
}
