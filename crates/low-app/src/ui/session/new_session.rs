//! A new session's empty transcript (ui-spec.md 6.12): centred in a block 520 wide, "What
//! should we do in api-server?" in `title` type, a line about the model in `ui`
//! `text_muted`, a card of three suggestions 40 high (a click puts the sentence in the
//! composer and does not send it; the last also switches to Plan mode), and a line of
//! hints in `small` `text_muted`.
//!
//! Under the model line, while the session's local model loads, its load sequence
//! (`loadbar`, ui-spec.md 5.10); and below the card the profile choice (5.17, F5-03): a
//! segmented control "Profile" of Code, General, Research and the user's own, on the
//! session's profile. Choosing another starts the new session over in that profile (the
//! profile is fixed once the first message is sent).

use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Look, Type};
use crate::ui::widgets::{Card, LoadSequence, Segmented, focus_ring_inside, state};
use egui::{Align, Context, Id, Key, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::ContextMeter;

/// A suggestion of the new-session card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suggestion {
    Explain,
    Fix,
    Plan,
}

impl Suggestion {
    pub const ALL: [Suggestion; 3] = [Suggestion::Explain, Suggestion::Fix, Suggestion::Plan];

    pub fn icon(self) -> Icon {
        match self {
            Suggestion::Explain => Icon::File,
            Suggestion::Fix => Icon::Check,
            Suggestion::Plan => Icon::Plan,
        }
    }

    /// The sentence it puts in the composer.
    pub fn text(self) -> &'static str {
        match self {
            Suggestion::Explain => "Explain how this project is organised",
            Suggestion::Fix => "Find and fix a failing test",
            Suggestion::Plan => "Plan a change without touching files",
        }
    }

    /// It also switches the session to Plan mode.
    pub fn plans(self) -> bool {
        self == Suggestion::Plan
    }
}

/// The hints under the card.
pub const HINTS: &str = "@ mentions a file · / lists commands · # remembers a note";

/// What the new-session state shows beyond the project and model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    /// The profiles to choose from, as `(id, name)`; none or one: no choice is shown.
    pub profiles: Vec<(String, String)>,
    /// The session's profile among them.
    pub chosen: usize,
    /// The session's local model loads: its load sequence.
    pub loading: Option<Load>,
}

/// A loading model, as the load sequence draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    pub model: String,
    pub stage: Option<low_types::LoadStage>,
    pub progress: Option<f32>,
    pub eta_ms: Option<u64>,
    pub elapsed_secs: f64,
}

impl Load {
    /// The load of a session's model (`AppState.loading`), `elapsed_secs` into it.
    pub fn of(l: &low_view::state::Loading, elapsed_secs: f64) -> Load {
        Load {
            model: l.model.clone(),
            stage: l.stage,
            progress: l.progress,
            eta_ms: l.eta_ms,
            elapsed_secs,
        }
    }
}

/// What the user did in the new-session state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub suggestion: Option<Suggestion>,
    /// Another profile was chosen: its id.
    pub profile: Option<String>,
}

/// The profiles to choose from in the order the host lists them, and the place of the
/// session's own (`None` is the default's).
pub fn profile_choice(
    profiles: &[low_types::ProfileInfo],
    session: Option<&str>,
    default: &str,
) -> (Vec<(String, String)>, usize) {
    let list: Vec<(String, String)> = profiles
        .iter()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();
    let want = session.unwrap_or(default);
    let chosen = list.iter().position(|(id, _)| id == want).unwrap_or(0);
    (list, chosen)
}

const BLOCK_W: f32 = 520.0;
const ROW: f32 = 40.0;
const ROW_PAD: f32 = 12.0;

/// The line about the model: "bonsai-2.5-27b on this computer · 64K context · reads about
/// 118 tok/s" for a local model, "claude-opus-5-5 · Anthropic" for a cloud one.
pub fn model_line(model: &str, meter: &ContextMeter) -> String {
    let (provider, name) = model.split_once('/').unwrap_or(("", model));
    if provider == "local" {
        let mut s = format!("{name} on this computer");
        if meter.window > 0 {
            s += &format!(" · {} context", low_view::format::tokens(meter.window));
        }
        if meter.read_tps > 0.0 {
            s += &format!(" · reads about {}", low_view::format::speed(meter.read_tps));
        }
        s
    } else {
        let who = match provider {
            "anthropic" => "Anthropic".to_string(),
            "openai" => "OpenAI".to_string(),
            "" => return name.to_string(),
            other => {
                let mut c = other.chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c).collect())
                    .unwrap_or_default()
            }
        };
        format!("{name} · {who}")
    }
}

/// The project's name from the session's folder.
pub fn project_name(cwd: &str) -> &str {
    let trimmed = cwd.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(trimmed)
}

fn height(ctx: &Context, look: &Look, title: &str, width: f32, extras: &Extras) -> f32 {
    let t = look.tokens();
    let g = look.layout(
        ctx,
        title,
        Type::Title,
        look.colors().text_strong,
        Fit::Wrap(width),
    );
    g.size().y
        + t.space.sp4
        + look.line(Type::Ui)
        + t.space.sp16
        + 3.0 * ROW
        + 2.0 * t.stroke.hairline
        + 2.0 * t.stroke.hairline
        + t.space.sp12
        + look.line(Type::Small)
        + if extras.profiles.len() > 1 {
            t.space.sp16 + look.size.control
        } else {
            0.0
        }
        + if extras.loading.is_some() {
            t.space.sp8 + LOAD_H
        } else {
            0.0
        }
}

/// The room the load sequence takes in the block.
const LOAD_H: f32 = 28.0;

/// Draw the new-session state centred in `area`. Returns the suggestion clicked and the
/// profile chosen.
pub fn show(
    ui: &mut Ui,
    area: Rect,
    project: &str,
    model: &str,
    extras: &Extras,
    id: Id,
) -> Outcome {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = area.width().min(BLOCK_W);
    let title = format!("What should we do in {project}?");
    let h = height(ui.ctx(), &look, &title, w, extras);
    let top = (area.center().y - h / 2.0).max(area.top());
    let block = Rect::from_min_size(pos2(area.center().x - w / 2.0, top), vec2(w, h));
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(block)
            .id_salt(id)
            .layout(egui::Layout::top_down(Align::Center)),
    );
    ui.spacing_mut().item_spacing.y = 0.0;
    let centred = |ui: &mut Ui, text: &str, ty: Type, color| {
        let mut job =
            egui::text::LayoutJob::single_section(text.to_string(), look.format(ty, color));
        job.wrap.max_width = w;
        job.halign = Align::Center;
        let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let (r, resp) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
        ui.painter().galley(pos2(r.center().x, r.top()), g, color);
        let text = text.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    };
    centred(&mut ui, &title, Type::Title, c.text_strong);
    ui.add_space(t.space.sp4);
    centred(&mut ui, model, Type::Ui, c.text_muted);
    if let Some(l) = &extras.loading {
        ui.add_space(t.space.sp8);
        let r = ui.allocate_exact_size(vec2(w, LOAD_H), Sense::hover()).0;
        let mut child = ui.new_child(UiBuilder::new().max_rect(r));
        LoadSequence::new(l.model.as_str())
            .stage(l.stage, l.progress, l.eta_ms)
            .elapsed(l.elapsed_secs)
            .show(&mut child);
    }
    ui.add_space(t.space.sp16);
    let mut chosen = None;
    Card::new().show(&mut ui, |ui| {
        for (k, s) in Suggestion::ALL.into_iter().enumerate() {
            if k > 0 {
                Card::separator(ui);
            }
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            let st = state(ui, &resp, true, None);
            if st.hovered {
                ui.painter().rect_filled(rect, 0.0, c.hover);
            }
            if st.pressed {
                ui.painter().rect_filled(rect, 0.0, c.pressed);
            }
            let icon = t.size.fixed.icon;
            let y = rect.center().y;
            icons::paint(
                ui.painter(),
                s.icon(),
                pos2(rect.left() + ROW_PAD + icon / 2.0, y),
                icon,
                c.text_muted,
            );
            let x = rect.left() + ROW_PAD + icon + t.space.sp8;
            let g = look.layout(
                ui.ctx(),
                s.text(),
                Type::Ui,
                c.text,
                Fit::Truncate(rect.right() - x - ROW_PAD),
            );
            ui.painter()
                .galley(pos2(x, y - g.size().y / 2.0), g, c.text);
            if st.ring {
                focus_ring_inside(ui.painter(), rect, t.radius.sm, &look);
            }
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, s.text()));
            let keys = resp.has_focus()
                && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
            if resp.clicked() || keys {
                chosen = Some(s);
            }
        }
    });
    ui.add_space(t.space.sp12);
    centred(&mut ui, HINTS, Type::Small, c.text_muted);
    let mut profile = None;
    if extras.profiles.len() > 1 {
        ui.add_space(t.space.sp16);
        let mut k = extras.chosen;
        let names: Vec<&str> = extras.profiles.iter().map(|(_, n)| n.as_str()).collect();
        let r = ui.add(Segmented::new(
            crate::ui::a11y::names::PROFILE,
            &mut k,
            names.iter(),
        ));
        if r.changed() && k != extras.chosen {
            profile = extras.profiles.get(k).map(|(id, _)| id.clone());
        }
    }
    Outcome {
        suggestion: chosen,
        profile,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_line_says_where_the_model_runs() {
        let meter = ContextMeter {
            window: 64_000,
            read_tps: 118.0,
            ..Default::default()
        };
        assert_eq!(
            model_line("local/bonsai-2.5-27b", &meter),
            "bonsai-2.5-27b on this computer · 64K context · reads about 118 tok/s"
        );
        assert_eq!(
            model_line("anthropic/claude-opus-5-5", &meter),
            "claude-opus-5-5 · Anthropic"
        );
        assert_eq!(model_line("mock/demo", &meter), "demo · Mock");
        assert_eq!(project_name("/Users/demo/code/api-server/"), "api-server");
        assert_eq!(project_name("C:\\code\\notes"), "notes");
    }

    #[test]
    fn the_profile_choice_is_on_the_sessions_profile() {
        let p = |id: &str, name: &str| low_types::ProfileInfo {
            id: id.into(),
            name: name.into(),
            about: String::new(),
            builtin: true,
            default_mode: None,
            tools: Vec::new(),
        };
        let list = [
            p("code", "Code"),
            p("general", "General"),
            p("research", "Research"),
        ];
        let (shown, k) = profile_choice(&list, None, "code");
        assert_eq!(shown.len(), 3);
        assert_eq!(k, 0, "no profile is the default's");
        assert_eq!(profile_choice(&list, Some("research"), "code").1, 2);
        assert_eq!(profile_choice(&list, None, "general").1, 1);
    }
}
