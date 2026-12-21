//! The Allow everything confirmation (plan-frontier 3.1.3, ui-spec.md 4.3 and 6.15): asked
//! the first time the mode is chosen in a project, once the host has said what the dialog
//! says ([`low_view::app::permissions`]).
//!
//! "Allow everything in api-server?", what the mode does, then three lines: the session's
//! own sandbox (or, when its commands do not run inside one, a warning strip with "Turn on
//! the sandbox"), what is still asked, and what is still blocked; how long it lasts; Cancel (the default, also Esc) and "Allow
//! everything". A click on the scrim does not close it. While the confirmation is written
//! the main button waits. The frame draws it with its other dialogs (`ui/frame.rs`).

use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{Button, Dialog, DialogAction, DialogOutcome};
use egui::{Color32, Context, Sense, Ui, pos2, vec2};
use low_types::{AllowAllInfo, NetMode, SandboxState, SessionSandbox};
use low_view::app::permissions::PermissionsAction;
use low_view::app::{AppModel, SettingsSection, UiAction};
use low_view::sandbox::AllowAllLine;

/// The dialog's id.
const SALT: &str = "low-allow-all";

/// The dialog's title for a project.
pub fn title(project: &str) -> String {
    format!("Allow everything in {project}?")
}

/// The dialog's sandbox line for the session it is chosen in: its own sandbox (`sb`, as the
/// host says), never the one Settings has now; while the host has not said, what
/// `info` says of Settings.
pub fn sandbox_line(info: &AllowAllInfo, sb: Option<&SessionSandbox>) -> AllowAllLine {
    match sb {
        Some(sb) => low_view::sandbox::allow_all_line(sb),
        None => low_view::sandbox::allow_all_line(&SessionSandbox {
            state: if info.sandbox {
                SandboxState::Verified
            } else {
                SandboxState::Off
            },
            net: NetMode::from_bool(info.network),
            ..Default::default()
        }),
    }
}

/// The two lines under the sandbox's, as (icon, words): what still asks, what is still
/// blocked.
pub fn lines(info: &AllowAllInfo) -> [(Icon, String); 2] {
    let asks = match info.ask_rules.len() {
        0 => "Still asked: erasing a disk or your home folder.".to_string(),
        1 => "Still asked: erasing a disk or your home folder; your \"ask first\" rule.".into(),
        n => format!(
            "Still asked: erasing a disk or your home folder; your {n} \"ask first\" rules."
        ),
    };
    let blocked = if info.deny_rules.is_empty() {
        "Still blocked: keys and credentials.".to_string()
    } else {
        "Still blocked: keys and credentials; your deny rules.".to_string()
    };
    [(Icon::Alert, asks), (Icon::Error, blocked)]
}

/// What the dialog says the mode does.
pub const TEXT: &str = "LOW will edit files and run commands in this session without asking.";
/// How long it lasts.
pub const LASTS: &str =
    "It lasts until you change the mode or this session closes. It is never a default.";

/// Draw the dialog while the model asks for it; what the user chose goes to `out`.
pub fn show(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    let Some(ask) = model
        .permissions
        .asking
        .as_ref()
        .filter(|a| a.shows_dialog())
    else {
        return;
    };
    let Some(info) = ask.info.as_ref() else {
        return;
    };
    let project = model
        .project(&ask.project)
        .map_or("this project", |p| p.name.as_str());
    let mut main = DialogAction::main(names::ALLOW_EVERYTHING);
    if ask.confirming {
        main = main.disabled("Saving the confirmation");
    }
    let mut sandbox_settings = false;
    let error = model.permissions.error.clone();
    let sandbox = sandbox_line(info, model.sandbox_of(&ask.session));
    let outcome = Dialog::new(SALT, title(project))
        .text(TEXT)
        .cancel_default()
        .scrim_keeps_open()
        .action(DialogAction::cancel("Cancel"))
        .action(main)
        .show(ctx, |ui| {
            let [asks, blocked] = lines(info);
            match &sandbox {
                AllowAllLine::Shield(words) => line(ui, Icon::Shield, words, None),
                AllowAllLine::Warning(words) => sandbox_settings = strip(ui, words),
            }
            line(ui, asks.0, &asks.1, None);
            line(ui, blocked.0, &blocked.1, None);
            let look = look(ui);
            let c = look.colors();
            let w = ui.available_width();
            let g = look.layout(ui.ctx(), LASTS, Type::Ui, c.text_muted, Fit::Wrap(w));
            ui.add(egui::Label::new(g));
            if let Some(e) = &error {
                let g = look.layout(ui.ctx(), e, Type::Small, c.error, Fit::Wrap(w));
                ui.add(egui::Label::new(g));
            }
        });
    if sandbox_settings {
        out.push(UiAction::Permissions(PermissionsAction::Cancel));
        out.push(UiAction::OpenSettings(SettingsSection::Permissions));
        Dialog::reset(ctx, SALT);
        return;
    }
    match outcome {
        Some(DialogOutcome::Action(1)) => {
            out.push(UiAction::Permissions(PermissionsAction::Confirm))
        }
        Some(DialogOutcome::Cancelled) => {
            out.push(UiAction::Permissions(PermissionsAction::Cancel));
        }
        _ => {}
    }
}

/// One of the dialog's lines: an icon 16 in its colour, then the words in `ui` `text`.
fn line(ui: &mut Ui, icon: Icon, text: &str, color: Option<Color32>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ink = color.unwrap_or(match icon {
        Icon::Alert => c.warning,
        Icon::Error => c.error,
        _ => c.text_muted,
    });
    let s = t.size.fixed.icon;
    let gap = t.space.sp8;
    let w = ui.available_width();
    let g = look.layout(ui.ctx(), text, Type::Ui, c.text, Fit::Wrap(w - s - gap));
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y.max(s)), Sense::hover());
    let first = g.rows.first().map_or(s, |r| r.size.y);
    icons::paint(
        ui.painter(),
        icon,
        pos2(rect.left() + s / 2.0, rect.top() + first / 2.0),
        s,
        ink,
    );
    ui.painter()
        .galley(pos2(rect.left() + s + gap, rect.top()), g, c.text);
    let text = text.to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
}

/// The strip when commands do not run inside the sandbox (off, none here, or refused):
/// `warning_soft`, the alert, the words and a soft small "Turn on the sandbox" (Settings ›
/// Permissions). Returns whether that was clicked.
fn strip(ui: &mut Ui, words: &str) -> bool {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let mut clicked = false;
    egui::Frame::new()
        .fill(c.warning_soft)
        .corner_radius(theme::corner(t.radius.sm))
        .inner_margin(egui::Margin::symmetric(
            t.space.sp8 as i8,
            t.space.sp6 as i8,
        ))
        .show(ui, |ui| {
            line(ui, Icon::Alert, words, Some(c.warning));
            clicked = ui.add(Button::new("Turn on the sandbox").small()).clicked();
        });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_say_what_still_asks_and_blocks() {
        let mut info = AllowAllInfo {
            acked: false,
            sandbox: true,
            network: false,
            ask_rules: vec!["bash(git push*)".into(), "bash(rm *)".into()],
            deny_rules: Vec::new(),
        };
        let [a, b] = lines(&info);
        assert!(a.1.ends_with("your 2 \"ask first\" rules."));
        assert_eq!(b.1, "Still blocked: keys and credentials.");
        info.deny_rules = vec!["read(~/.aws/*)".into()];
        let [_, b] = lines(&info);
        assert!(b.1.ends_with("your deny rules."));
        assert_eq!(title("api-server"), "Allow everything in api-server?");
    }

    /// The session's own sandbox, not Settings': one opened with it off says so although
    /// Settings has it on now; the allowlist is not "no network"; a failed check refuses.
    #[test]
    fn the_sandbox_line_is_the_session_s_own() {
        let info = AllowAllInfo {
            sandbox: true,
            ..Default::default()
        };
        let shield = |l: AllowAllLine| match l {
            AllowAllLine::Shield(w) => w,
            AllowAllLine::Warning(w) => panic!("a warning: {w}"),
        };
        let fallback = shield(sandbox_line(&info, None));
        assert!(fallback.contains("cannot use the network"), "{fallback}");
        assert_eq!(
            sandbox_line(&info, Some(&SessionSandbox::default())),
            AllowAllLine::Warning("Sandbox off: commands can change anything you can")
        );
        let allow = SessionSandbox {
            state: SandboxState::Verified,
            net: NetMode::Allowlist,
            ..Default::default()
        };
        let words = shield(sandbox_line(&info, Some(&allow)));
        assert!(!words.contains("cannot use the network"), "{words}");
        assert!(
            words.ends_with("runs as administrator or runs what LOW cannot read."),
            "{words}"
        );
        let failed = SessionSandbox {
            state: SandboxState::Failed,
            ..Default::default()
        };
        assert!(matches!(
            sandbox_line(&info, Some(&failed)),
            AllowAllLine::Warning(w) if w.contains("refused")
        ));
    }
}
