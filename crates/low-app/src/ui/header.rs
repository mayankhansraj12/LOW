//! The header (ui-spec.md 6.1.2): `header` high, side padding 8, 8 between groups, 4
//! between the controls at the right.
//!
//! ```text
//! [=]  api-server  >  Fix flaky parser test        [ Rich | Terminal ]  [Review 4]  [|=]  [...]
//! ```
//!
//! The sidebar toggle; the project (a menu) and the session's title (double click or Enter
//! renames it in place); the Allow everything chip while the session runs in that mode (a
//! click returns it to Ask, plan-frontier 3.1.3); the view switch; the Review chip, shown
//! when the session changed files ("Review 4", its counts in the tooltip); the inspector
//! toggle; More. With no session on screen it holds the sidebar toggle and the word LOW.
//! Below 640 wide the project and the Review chip give way; the Allow everything chip
//! stays.
//!
//! While the running turn has sub-agents, the Sub-agents chip sits between the Allow
//! everything chip and the view switch (the plan for parallel sub-agents, 4.2): "3
//! sub-agents", "3 sub-agents · 1 waiting", the count alone in a compact window. It shows
//! the Agents tab, or closes the inspector when that tab is showing. Its glyph is still; it
//! moves only when it appears or its state changes, and never asks for a frame otherwise.

use super::UiCache;
use super::a11y::names;
use super::frame;
use super::icons::{self, Icon};
use super::motion::Motion;
use super::theme::{Fit, Type, look};
use super::widgets::{self, Chip, IconButton, Keys, Menu, MenuEntry, Segmented, TextField};
use egui::accesskit::HasPopup;
use egui::os::OperatingSystem;
use egui::{
    Align, Id, Key, KeyboardShortcut, Layout, Modifiers, Rect, Response, Role, Sense, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::{PermissionMode, SessionId};
use low_view::agents::{Chip as AgentsChip, ChipTone};
use low_view::app::permissions::PermissionsAction;
use low_view::app::{AppModel, SessionFacts, UiAction, ViewMode};
use low_view::group::{Pane, WidthClass};

/// What the header keeps between frames: the title being renamed.
#[derive(Default)]
struct HeaderCache {
    renaming: Option<(SessionId, String)>,
    /// Give the rename field the focus on the next frame.
    focus: bool,
}

/// Start renaming a session's title in place (the header's double click, Enter on the
/// title, and "Rename" in a menu).
pub fn rename(cache: &mut UiCache, id: &SessionId, title: &str) {
    let c = cache.get::<HeaderCache>();
    c.renaming = Some((id.clone(), title.to_string()));
    c.focus = true;
}

/// The accessible name of the rename field. 8.3 names no such field.
pub const RENAME_FIELD: &str = "Session title";

fn shortcut(ui: &Ui, m: Modifiers, key: Key) -> Keys {
    Keys::of_os(KeyboardShortcut::new(m, key), ui.ctx().os())
}

/// ⌥⌘B on macOS, Ctrl+Shift+B elsewhere.
pub fn inspector_keys(os: OperatingSystem) -> KeyboardShortcut {
    if os == OperatingSystem::Mac {
        KeyboardShortcut::new(Modifiers::ALT | Modifiers::COMMAND, Key::B)
    } else {
        KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::B)
    }
}

/// The width of the view switch, as `widgets::Segmented` lays it out.
fn switch_width(ui: &Ui) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    let seg = |label: &str| {
        2.0 * t.space.sp8
            + look.text_width(ui.ctx(), label, Type::Small)
            + t.size.fixed.icon_sm
            + t.space.sp6
    };
    2.0 * (t.stroke.hairline + t.space.sp2) + seg(names::RICH) + seg(names::TERMINAL) + t.space.sp2
}

/// The Review chip's words: "Review 4", the number of files changed (ui-spec.md 6.1.2).
pub fn chip_label(f: &SessionFacts) -> String {
    format!("Review {}", f.files)
}

/// The chip a session in Allow everything shows: "Allow everything" on `warning_soft` with
/// the shield in `warning`; its name says what a click does.
fn allow_all_chip() -> Chip<'static> {
    Chip::new(names::ALLOW_EVERYTHING)
        .warn()
        .icon(Icon::Shield)
        .clickable()
        .name(names::STOP_ALLOWING_EVERYTHING)
}

/// The chip's label: `small` at weight 500, in `text`.
fn chip_galley(ui: &Ui, f: &SessionFacts) -> std::sync::Arc<egui::Galley> {
    let look = look(ui);
    let c = look.colors();
    let mut fmt = look.format(Type::Small, c.text);
    if look.weights {
        fmt.coords.clear();
        fmt.coords.push(b"wght", 500.0);
    }
    super::theme::layout_format(ui.ctx(), chip_label(f), fmt, Fit::Extend)
}

fn chip_width(ui: &Ui, f: &SessionFacts) -> f32 {
    2.0 * look(ui).tokens().space.sp8 + chip_galley(ui, f).size().x
}

/// The Review chip: "Review 4" in a ghost button, neutral; the counts are in its tooltip
/// ("4 files, 50 added, 8 removed"), not in colour in the chrome (D6).
fn changes_chip(ui: &mut Ui, f: &SessionFacts) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = chip_width(ui, f);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, look.size.control), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = super::theme::corner(t.radius.sm);
        if resp.is_pointer_button_down_on() {
            p.rect_filled(rect, r, c.pressed);
        } else if resp.hovered() {
            p.rect_filled(rect, r, c.hover);
        }
        let g = chip_galley(ui, f);
        let y = rect.center().y;
        p.galley(
            pos2(rect.left() + t.space.sp8, y - g.size().y / 2.0),
            g,
            c.text,
        );
        if resp.has_focus() && super::theme::focus_visible(ui.ctx()) {
            let st = t.stroke.focus;
            p.rect_stroke(
                rect.expand(t.stroke.focus_offset + st / 2.0),
                super::theme::corner(t.radius.sm + t.stroke.focus_offset + st / 2.0),
                egui::Stroke::new(st, c.accent),
                egui::StrokeKind::Middle,
            );
        }
    }
    let spoken = f.changes_spoken();
    resp.widget_info(|| WidgetInfo {
        label: Some(names::REVIEW.to_string()),
        current_text_value: Some(spoken.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    let keys = shortcut(ui, Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
    widgets::tooltip::show(&resp, &f.changes_spoken(), Some(&keys));
    resp
}

/// Show agents (`view.agents`): ⇧⌘G, Ctrl+Shift+G.
pub fn agents_keys(os: OperatingSystem) -> Keys {
    Keys::of_os(
        KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::G),
        os,
    )
}

/// The Sub-agents chip of the running turn, when it has sub-agents (4.2).
pub fn agents_chip(f: &SessionFacts) -> Option<AgentsChip> {
    // The facts count the running turn's sub-agents only, all zero when none runs.
    low_view::agents::chip(&f.agents, true)
}

/// The chip's glyph and its colour, by its state.
fn agents_glyph(tone: ChipTone, c: &super::theme::Colors32) -> (icons::Glyph, egui::Color32) {
    match tone {
        ChipTone::Live => (icons::Glyph::RingDot, c.accent),
        ChipTone::Waiting => (icons::Glyph::DiamondFilled, c.warning),
        ChipTone::Done => (icons::Glyph::Check, c.success_quiet),
        ChipTone::Failed => (icons::Glyph::Cross, c.error_quiet),
        ChipTone::Stopped => (icons::Glyph::Dash, c.text_muted),
    }
}

/// The chip's label: the count alone in a compact window.
fn agents_label(chip: &AgentsChip, compact: bool) -> &str {
    if compact { &chip.compact } else { &chip.label }
}

/// The chip's width: padding 6, the 12 glyph and 4, the label in tabular figures.
fn agents_width(ui: &Ui, chip: &AgentsChip, compact: bool) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    2.0 * t.space.sp6
        + t.size.fixed.status_glyph
        + t.space.sp4
        + look.numbers_width(ui.ctx(), agents_label(chip, compact), Type::Small)
}

/// The Sub-agents chip (4.2): 20 high in a hit area of `hit_min`, `accent_soft` while live,
/// `warning_soft` while one waits for the user, quiet with no fill once all ended. A button
/// named "Sub-agents", its value the counts ("2 working, 1 waiting for you"). It appears
/// with opacity and `pill_scale` over `base_ms`; a new state pops its glyph over `fast_ms`.
fn agents_chip_ui(ui: &mut Ui, chip: &AgentsChip, tip: &str, compact: bool, id: Id) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let m = &t.motion;
    let w = agents_width(ui, chip, compact);
    let h = t.size.fixed.hit_min.max(t.size.fixed.chip);
    let (hit, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let appear = Motion::tween_from(
        &ctx,
        id.with("appear"),
        Some(0.0),
        1.0,
        m.base_ms,
        low_view::motion::Curve::enter(),
    );
    // A new state: the glyph pops from `pop_scale` to 1.
    let key = id.with("tone");
    let (tone, n) = ctx
        .data(|d| d.get_temp::<(ChipTone, u32)>(key))
        .unwrap_or((chip.tone, 0));
    let n = if tone != chip.tone { n + 1 } else { n };
    ctx.data_mut(|d| d.insert_temp(key, (chip.tone, n)));
    let popped = Motion::tween(
        &ctx,
        id.with("pop"),
        n as f32,
        m.fast_ms,
        low_view::motion::Curve::enter(),
    );
    let k = (1.0 - (n as f32 - popped)).clamp(0.0, 1.0);
    let pop = m.pop_scale - (m.pop_scale - 1.0) * k;
    if ui.is_rect_visible(hit) {
        let scale = m.pill_scale + (1.0 - m.pill_scale) * appear;
        let rect = Rect::from_center_size(hit.center(), vec2(w, t.size.fixed.chip) * scale);
        let mut p = ui.painter().clone();
        p.set_opacity(p.opacity() * appear);
        let r = super::theme::corner(t.radius.xs);
        let fill = match chip.tone {
            ChipTone::Live => Some(c.accent_soft),
            ChipTone::Waiting => Some(c.warning_soft),
            ChipTone::Done | ChipTone::Failed | ChipTone::Stopped => None,
        };
        if let Some(fill) = fill {
            p.rect_filled(rect, r, fill);
        } else {
            p.rect_stroke(
                rect,
                r,
                egui::Stroke::new(t.stroke.hairline, c.border),
                egui::StrokeKind::Inside,
            );
        }
        if resp.is_pointer_button_down_on() {
            p.rect_filled(rect, r, c.pressed);
        } else if resp.hovered() {
            p.rect_filled(rect, r, c.hover);
        }
        let gs = t.size.fixed.status_glyph;
        let (glyph, ink) = agents_glyph(chip.tone, &c);
        let at = pos2(
            rect.left() + t.space.sp6 * scale + gs * scale / 2.0,
            rect.center().y,
        );
        // In steps of 0.05, so the icon cache holds a few sizes only.
        let size = ((gs * scale * pop) * 20.0).round() / 20.0;
        icons::paint(&p, glyph, at, size, ink);
        let text = match chip.tone {
            ChipTone::Live | ChipTone::Waiting => c.text,
            _ => c.text_muted,
        };
        let g = look.layout_numbers(
            &ctx,
            agents_label(chip, compact),
            Type::Small,
            text,
            Fit::Extend,
        );
        let x = rect.left() + (t.space.sp6 + gs + t.space.sp4) * scale;
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, text);
        if resp.has_focus() && super::theme::focus_visible(&ctx) {
            let st = t.stroke.focus;
            p.rect_stroke(
                rect.expand(t.stroke.focus_offset + st / 2.0),
                super::theme::corner(t.radius.xs + t.stroke.focus_offset + st / 2.0),
                egui::Stroke::new(st, c.accent),
                egui::StrokeKind::Middle,
            );
        }
    }
    let value = chip.value.clone();
    resp.widget_info(|| WidgetInfo {
        label: Some(names::SUB_AGENTS.to_string()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    widgets::tooltip::show(&resp, tip, Some(&agents_keys(ctx.os())));
    resp
}

/// The project in the crumb: `ui` `text_muted`, a menu on click.
/// The project's name, a menu; its tooltip says the folder the session works in.
fn project_crumb(ui: &mut Ui, name: &str, folder: &str, room: f32) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp4;
    let g = look.layout(
        ui.ctx(),
        name,
        Type::Ui,
        c.text_muted,
        Fit::Truncate((room - 2.0 * pad).max(0.0)),
    );
    let w = g.size().x + 2.0 * pad;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, look.size.control), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let open = Menu::is_open(ui.ctx(), resp.id);
        if resp.hovered() || open {
            p.rect_filled(rect, super::theme::corner(t.radius.sm), c.hover);
        }
        let cut = g.elided;
        p.galley(
            pos2(rect.left() + pad, rect.center().y - g.size().y / 2.0),
            g,
            c.text_muted,
        );
        if !open {
            let tip = if cut {
                format!("{name}\n{folder}")
            } else {
                folder.to_string()
            };
            widgets::tooltip::show(&resp, &tip, None);
        }
    }
    let name = name.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_has_popup(HasPopup::Menu));
    resp
}

/// The session's title: a heading in `ui_strong` `text_strong`, cut with an ellipsis.
fn title(ui: &mut Ui, text: &str, room: f32) -> Response {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let g = look.layout(
        ui.ctx(),
        text,
        Type::UiStrong,
        c.text_strong,
        Fit::Truncate(room.max(0.0)),
    );
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x, look.size.control), Sense::click());
    if ui.is_rect_visible(rect) {
        let cut = g.elided;
        ui.painter().galley(
            pos2(rect.left(), rect.center().y - g.size().y / 2.0),
            g,
            c.text_strong,
        );
        if cut {
            widgets::tooltip::show(&resp, text, None);
        }
        if resp.has_focus() && super::theme::focus_visible(ui.ctx()) {
            let st = t.stroke.focus;
            ui.painter().rect_stroke(
                rect.expand(t.stroke.focus_offset + st / 2.0),
                super::theme::corner(t.radius.xs),
                egui::Stroke::new(st, c.accent),
                egui::StrokeKind::Middle,
            );
        }
    }
    let text = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &text));
    resp
}

/// The word LOW, when no session is on screen.
fn word(ui: &mut Ui) {
    let look = look(ui);
    let c = look.colors();
    let g = look.layout(
        ui.ctx(),
        names::LOW,
        Type::UiStrong,
        c.text_strong,
        Fit::Extend,
    );
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x, look.size.control), Sense::hover());
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - g.size().y / 2.0),
        g,
        c.text_strong,
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, names::LOW));
}

/// Draw the header into `ui`, the band above the chat area.
pub fn show(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let band = ui.max_rect();
    let pad = t.space.sp8;
    let compact = WidthClass::of(ui.ctx().content_rect().width()) == WidthClass::Compact;
    let os = ui.ctx().os();
    let row = |ui: &mut Ui, r: Rect| {
        ui.new_child(
            UiBuilder::new()
                .max_rect(r)
                .layout(Layout::left_to_right(Align::Center)),
        )
    };
    let inner = Rect::from_min_max(
        pos2(band.left() + pad, band.top()),
        pos2(band.right() - pad, band.bottom()),
    );
    let session = model.active_row().cloned();
    let facts = session
        .as_ref()
        .map(|s| model.facts(&s.id))
        .unwrap_or_default();
    let show_chip = facts.files > 0 && !compact;
    let allow_all = (facts.mode == PermissionMode::AllowAll).then(allow_all_chip);
    let agents = agents_chip(&facts);
    let agents_id = Id::unique(("low-agents-chip", session.as_ref().map(|s| s.id.0.clone())));
    if agents.is_none() {
        // Gone: at rest at 0 at once, so it appears again when the next turn has some.
        Motion::tween(
            ui.ctx(),
            agents_id.with("appear"),
            0.0,
            0,
            low_view::motion::Curve::exit(),
        );
    }
    // The controls at the right, measured first so the title gets what is left; drawn
    // after it, so Tab follows reading order.
    let right_w = if session.is_some() {
        let gap = t.space.sp4;
        let mut w = switch_width(ui) + gap + look.size.control + gap + look.size.control;
        if show_chip {
            w += chip_width(ui, &facts) + gap;
        }
        if let Some(chip) = &allow_all {
            w += chip.width(ui) + gap;
        }
        if let Some(chip) = &agents {
            w += agents_width(ui, chip, compact) + gap;
        }
        w
    } else {
        0.0
    };
    let left = Rect::from_min_max(
        inner.min,
        pos2(
            (inner.right() - right_w - t.space.sp8).max(inner.left()),
            inner.bottom(),
        ),
    );
    let mut l = row(ui, left);
    l.spacing_mut().item_spacing.x = t.space.sp8;
    let sidebar_on = model.layout.shown(Pane::Sidebar);
    let toggle = l.add(
        IconButton::new(Icon::Sidebar, names::SIDEBAR)
            .toggled(sidebar_on)
            .shortcut(shortcut(&l, Modifiers::COMMAND, Key::B)),
    );
    if toggle.clicked() {
        out.push(UiAction::ToggleSidebar);
    }
    let Some(row_s) = session else {
        word(&mut l);
        return;
    };
    let id = row_s.id.clone();
    let (project, folder) = model
        .project(&row_s.project)
        .map(|p| (p.name.clone(), low_core::config::Paths::pretty(&p.path)))
        .unwrap_or_else(|| ("(unknown folder)".into(), String::new()));
    let title_text = model.title(&id);
    l.spacing_mut().item_spacing.x = t.space.sp6;
    if !compact {
        let room = (l.available_width() * 0.4).max(0.0);
        let crumb = project_crumb(&mut l, &project, &folder, room);
        let entries = [
            MenuEntry::item("New session here"),
            MenuEntry::item("Show in the file manager"),
            MenuEntry::item("Copy path"),
        ];
        match Menu::new(&entries).show(&mut l, &crumb) {
            Some(0) => out.push(UiAction::NewSession(Some(row_s.project.clone()))),
            Some(1) => out.push(UiAction::RevealProject(row_s.project.clone())),
            Some(2) => out.push(UiAction::CopyPath(row_s.project.clone())),
            _ => {}
        }
        let (r, _) = l.allocate_exact_size(vec2(12.0, look.size.control), Sense::hover());
        icons::paint(
            l.painter(),
            Icon::ChevronRight,
            r.center(),
            12.0,
            look.colors().text_disabled,
        );
    }
    // The title, or the field that renames it.
    let hc = cache.get::<HeaderCache>();
    if hc.renaming.as_ref().is_some_and(|(r, _)| *r != id) {
        hc.renaming = None;
    }
    if let Some((_, text)) = hc.renaming.as_mut() {
        let cancel = l.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let w = l.available_width().clamp(0.0, 360.0);
        let mut field = l.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
            l.cursor().min,
            vec2(w, l.max_rect().height()),
        )));
        field.set_width(w);
        let edit_id = Id::unique("low-header-rename");
        let resp = field.add(TextField::new(text, RENAME_FIELD).small().id(edit_id));
        if std::mem::take(&mut hc.focus) {
            resp.request_focus();
        }
        let enter = resp.lost_focus() && l.input(|i| i.key_pressed(Key::Enter));
        if cancel {
            hc.renaming = None;
        } else if enter {
            let title = text.clone();
            hc.renaming = None;
            out.push(UiAction::RenameSession {
                id: id.clone(),
                title,
            });
        } else if resp.lost_focus() {
            // Clicking elsewhere keeps the old title (only Enter saves).
            hc.renaming = None;
        }
    } else {
        let room = l.available_width();
        let title_resp = title(&mut l, &title_text, room);
        let enter =
            title_resp.has_focus() && l.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        if title_resp.double_clicked() || enter {
            rename(cache, &id, &title_text);
            l.ctx().request_repaint();
        }
    }

    // The controls at the right, in reading order.
    let right = Rect::from_min_max(pos2(inner.right() - right_w, inner.top()), inner.max);
    let mut r = row(ui, right);
    r.spacing_mut().item_spacing.x = t.space.sp4;
    if let Some(chip) = allow_all {
        let resp = r.add(chip);
        widgets::tooltip::show(&resp, "Back to Ask", None);
        if resp.clicked() {
            out.push(UiAction::Permissions(PermissionsAction::Stop {
                session: id.clone(),
            }));
        }
    }
    // The tooltip's time counts on the app's clock, as the Agents tab's does.
    let agents_tip = agents.as_ref().map(|chip| {
        let now_ms = (model.clock.unix.max(0) as u64) * 1000;
        low_view::agents::chip_tip(chip, facts.agents_since_ms, now_ms)
    });
    if let (Some(chip), Some(tip)) = (&agents, &agents_tip)
        && agents_chip_ui(&mut r, chip, tip, compact, agents_id).clicked()
    {
        out.push(UiAction::ShowAgents);
    }
    let mut view = match model.view(&id) {
        ViewMode::Rich => 0,
        ViewMode::Terminal => 1,
    };
    // A compact window shows the view switch's icons only (ui-spec.md 4.5).
    let compact = ui.ctx().content_rect().width() < t.layout.breakpoint_compact;
    let switch = r.add(
        Segmented::new(
            names::VIEW,
            &mut view,
            [(names::RICH, Icon::Chat), (names::TERMINAL, Icon::Terminal)],
        )
        .icons_only(compact),
    );
    widgets::tooltip::show(&switch, "Terminal view", Some(&Keys::from(Key::F2)));
    if switch.changed() {
        out.push(UiAction::SetView {
            id: id.clone(),
            view: if view == 1 {
                ViewMode::Terminal
            } else {
                ViewMode::Rich
            },
        });
    }
    if show_chip && changes_chip(&mut r, &facts).clicked() {
        out.push(UiAction::ShowReview);
    }
    let inspector = r.add(
        IconButton::new(Icon::Inspector, names::INSPECTOR)
            .toggled(model.layout.shown(Pane::Inspector))
            .shortcut(Keys::of_os(inspector_keys(os), os)),
    );
    if inspector.clicked() {
        out.push(UiAction::ToggleInspector);
    }
    let more = r.add(IconButton::new(Icon::More, names::MORE_ACTIONS).menu());
    // Fork: a new session from all of this one's log (ui-spec.md 7.5, F5-08).
    let entries = [
        MenuEntry::item("Rename"),
        MenuEntry::item(names::FORK),
        MenuEntry::item("Copy resume command"),
        MenuEntry::item("Archive"),
    ];
    match Menu::new(&entries)
        .name(names::MORE_ACTIONS)
        .show(&mut r, &more)
    {
        Some(0) => rename(cache, &id, &title_text),
        Some(1) => out.push(UiAction::ForkSession {
            id: id.clone(),
            at: None,
        }),
        Some(2) => out.push(UiAction::CopyResumeCommand(id.clone())),
        Some(3) => frame::archive(model, cache, id, out),
        _ => {}
    }
}
