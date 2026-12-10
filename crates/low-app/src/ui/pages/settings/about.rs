//! Settings › About (ui-spec.md 6.4): the mark and LOW, the version, "Check for updates"
//! with what it found, the licence, the links, the privacy line and the licences of
//! bundled components.

use super::{Page, gap, lit};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{
    Button, Chip, Dialog, DialogAction, DialogOutcome, Disclosure, ProgressBar,
};
use egui::{Sense, Ui, vec2};
use low_view::app::UiAction;
use low_view::app::settings::{
    LICENSE, PRIVACY, SettingsAction, UpdateButton, updates_reason, updates_view,
};

/// The links, with the pages they open.
pub const LINKS: [(&str, &str); 3] = [
    ("Documentation", low_types::DOCS_URL),
    ("Source", low_types::SOURCE_URL),
    ("Report a problem", low_types::REPORT_URL),
];
/// What the disclosure holds.
pub const LICENCES_NOTE: &str = "The licences of the components bundled with LOW are not \
     listed here yet; each crate's licence is in its own repository.";

pub fn show(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    ui.horizontal(|ui| {
        let size = t.size.fixed.icon * 2.0;
        let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        icons::paint(ui.painter(), Icon::Logo, r.center(), size, c.accent);
        super::text(ui, "LOW", Type::Title, c.text_strong, 120.0);
    });
    ui.add_space(t.space.sp8);
    lit(ui, p.lit("about.version"), |ui| {
        let w = ui.available_width();
        super::text(
            ui,
            &format!("Version {}", p.s.facts.version),
            Type::Ui,
            c.text_muted,
            w,
        );
    });
    ui.add_space(t.space.sp8);
    lit(ui, p.lit("about.updates"), |ui| {
        ui.horizontal(|ui| {
            let mut b = Button::new("Check for updates").icon(Icon::Refresh);
            if let Some(why) = updates_reason(p.s) {
                b = b.disabled(why);
            }
            if ui.add(b).clicked() {
                p.send(SettingsAction::CheckUpdates);
            }
        });
        update_result(ui, p);
    });
    ui.add_space(t.space.sp8);
    lit(ui, p.lit("about.license"), |ui| {
        ui.horizontal(|ui| {
            ui.add(Chip::new(LICENSE).quiet());
        });
    });
    gap(ui);
    lit(ui, p.lit("about.links"), |ui| {
        ui.horizontal(|ui| {
            for (link, url) in LINKS {
                let open = ui.add(Button::new(link).ghost().icon(Icon::External));
                if open.clicked() {
                    p.send(SettingsAction::OpenLink(url.into()));
                }
                open.on_hover_text(url);
            }
        });
    });
    gap(ui);
    lit(ui, p.lit("about.privacy"), |ui| {
        let w = ui.available_width();
        super::text(ui, PRIVACY, Type::Ui, c.text_muted, w);
    });
    gap(ui);
    lit(ui, p.lit("about.licences"), |ui| {
        let id = egui::Id::unique("settings-about-licences");
        let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        Disclosure::new("Licences of bundled components", &mut open).show(ui, |ui| {
            let w = ui.available_width();
            super::text(ui, LICENCES_NOTE, Type::Small, c.text_muted, w);
        });
        ui.data_mut(|d| d.insert_temp(id, open));
    });
}

/// The words of the update's controls (the main button's are `UpdateButton::label`).
pub const CANCEL: &str = "Cancel";
pub const COPY: &str = "Copy";
pub const WHATS_NEW: &str = "What's new";
/// The progress bar's name for assistive technology.
pub const UPDATE_PROGRESS: &str = "Update progress";
/// The question before "Restart now" stops sessions that work, as the Mac app asks it.
const ASK_RESTART: &str = "low-ask-restart-update";

/// "2 sessions are still working." (the Mac app's words, 7.8)
pub fn still_working(n: usize) -> String {
    if n == 1 {
        "1 session is still working.".into()
    } else {
        format!("{n} sessions are still working.")
    }
}

/// "They stop now and can be resumed later."
pub fn they_stop(n: usize) -> &'static str {
    if n == 1 {
        "It stops now and can be resumed later."
    } else {
        "They stop now and can be resumed later."
    }
}

/// The sessions with a turn at work: "Restart now" asks before stopping them.
pub fn working_sessions(model: &low_view::app::AppModel) -> usize {
    model.statuses.values().filter(|s| s.is_active()).count()
}

/// The "Check for updates" area under its button (About and General): what the last
/// check found, then the update itself (`updates_view`): its line and detail, a progress
/// bar while it downloads, the command that finishes it with "Copy", the main button
/// (Update, Restart now or Try again), Cancel, and "What's new" last.
pub fn update_result(ui: &mut Ui, p: &mut Page) {
    let Some(v) = updates_view(p.s) else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    ui.horizontal(|ui| {
        ui.add_space(t.space.sp12);
        ui.vertical(|ui| {
            let w = (ui.available_width() - t.space.sp12).clamp(120.0, 360.0);
            super::text(ui, &v.line, Type::Ui, c.text_muted, w);
            if let Some(detail) = &v.detail {
                super::text(ui, detail, Type::Small, c.text_muted, w);
            }
            if let Some(fraction) = v.progress {
                ui.add_space(t.space.sp4);
                ui.allocate_ui(vec2(w, 0.0), |ui| {
                    ui.set_width(w);
                    match fraction {
                        Some(f) => {
                            ui.add(ProgressBar::new(UPDATE_PROGRESS, f));
                        }
                        None => {
                            busy_bar(ui, UPDATE_PROGRESS);
                        }
                    }
                });
            }
            if let Some(command) = &v.command {
                ui.add_space(t.space.sp4);
                ui.horizontal(|ui| {
                    let cw = (w - 80.0).max(120.0);
                    super::text(ui, command, Type::Code, c.text, cw);
                    let copy = Button::new(COPY).ghost().small().icon(Icon::Copy);
                    if ui.add(copy).clicked() {
                        p.send(SettingsAction::CopyUpdateCommand);
                    }
                });
            }
            if v.primary.is_some() || v.cancel {
                ui.add_space(t.space.sp4);
                ui.horizontal(|ui| {
                    if let Some(b) = v.primary {
                        primary(ui, p, b);
                    }
                    if v.cancel && ui.add(Button::new(CANCEL)).clicked() {
                        p.send(SettingsAction::CancelUpdate);
                    }
                });
            }
            if let Some(url) = &v.whats_new {
                let link = Button::new(WHATS_NEW).ghost().small().icon(Icon::External);
                let r = ui.add(link);
                if r.clicked() {
                    p.out.push(UiAction::OpenUrl(url.clone()));
                }
                r.on_hover_text(url.as_str());
            }
        });
    });
    ui.add_space(t.space.sp8);
    ask_restart(ui.ctx(), p);
}

/// The main button. "Restart now" asks first while sessions work.
fn primary(ui: &mut Ui, p: &mut Page, b: UpdateButton) {
    if !ui.add(Button::new(b.label()).primary()).clicked() {
        return;
    }
    if b == UpdateButton::Restart && working_sessions(p.model) > 0 {
        ui.ctx().data_mut(|d| d.insert_temp(ask_id(), true));
    } else {
        p.send(b.action());
    }
}

fn ask_id() -> egui::Id {
    egui::Id::unique(ASK_RESTART)
}

/// "2 sessions are still working. They stop now and can be resumed later." [Cancel]
/// [Restart], while it is open. A session that stopped meanwhile counts no more; none
/// left, it asks no more.
fn ask_restart(ctx: &egui::Context, p: &mut Page) {
    if !ctx.data(|d| d.get_temp::<bool>(ask_id())).unwrap_or(false) {
        return;
    }
    let n = working_sessions(p.model);
    let outcome = if n == 0 {
        Some(DialogOutcome::Action(1))
    } else {
        Dialog::new(ASK_RESTART, still_working(n))
            .text(they_stop(n))
            .action(DialogAction::cancel(CANCEL))
            .action(DialogAction::main("Restart"))
            .show(ctx, |_| ())
    };
    let Some(outcome) = outcome else {
        return;
    };
    ctx.data_mut(|d| d.remove::<bool>(ask_id()));
    Dialog::reset(ctx, ASK_RESTART);
    if outcome == DialogOutcome::Action(1) {
        p.send(SettingsAction::RestartToUpdate);
    }
}

/// A progress bar whose end is not known yet: a band that sweeps along the track (still,
/// in the reduced tier), named for assistive technology with no value.
fn busy_bar(ui: &mut Ui, name: &str) {
    use crate::ui::motion::{self, Motion};
    use low_view::motion::Cause;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let h = t.size.fixed.progress;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let r = crate::ui::theme::corner(t.radius.pill);
        let p = ui.painter();
        p.rect_filled(rect, r, c.border);
        let band = (w * 0.3).round();
        let x = if motion::tier(ui.ctx()).transitions() {
            Motion::ambient(ui.ctx(), Cause::Loading);
            let period = 1.4;
            let at = (Motion::clock(ui.ctx()) % period / period) as f32;
            rect.left() - band + (w + band) * at
        } else {
            rect.left()
        };
        let fill = egui::Rect::from_min_max(
            egui::pos2(x.max(rect.left()), rect.top()),
            egui::pos2((x + band).min(rect.right()), rect.bottom()),
        );
        if fill.width() > 0.0 {
            p.rect_filled(fill, r, c.accent);
        }
    }
    let name = name.to_string();
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::ProgressIndicator, true, &name)
    });
}
