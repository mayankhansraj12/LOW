//! Rows (ui-spec.md 5.13): session, project, "show more", navigation, file, settings and
//! list rows. All have radius `r.sm`, the `hover` layer on hover and the `selected` layer
//! when selected; in the high-contrast profile a selected row also gets a 1 pt `border`
//! outline. The focus ring is drawn inside the row, so a scrolling list never clips it.
//!
//! A list is one Tab stop with arrows inside (ui-spec.md 7.2): rows in such a list are
//! [`list_item`](SessionRow::list_item)s, not Tab stops of their own, and show the ring when
//! they are the list's current row.

use super::chip::{Badge, Keys};
use super::icon_button::{IconButton, SMALL};
use super::picker::{Menu, MenuEntry};
use super::status::SessionState;
use super::toggle::{BOX, TOGGLE, paint_box, paint_radio};
use super::{Preview, allocate, focus_ring_inside, painter, sense, state, text_pos, tooltip};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Colors32, Fit, Look, Type, look};
use egui::{
    Color32, EventFilter, Key, Modifiers, Painter, Rect, Response, Role, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2, Widget, WidgetInfo, pos2, vec2,
};
use std::borrow::Cow;

/// How a row is reached by keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Reach {
    /// A Tab stop of its own.
    #[default]
    Tab,
    /// Inside a list that has the focus; `true` when it is the current row.
    List(bool),
}

/// The background of a row: selected, hovered and pressed layers, and the high-contrast
/// outline of a selected row.
fn paint_row(p: &Painter, look: &Look, rect: Rect, selected: bool, hovered: bool, pressed: bool) {
    let t = look.tokens();
    let c = look.colors();
    let r = theme::corner(t.radius.sm);
    if selected {
        p.rect_filled(rect, r, c.selected);
        if look.palette.high_contrast {
            p.rect_stroke(
                rect,
                r,
                Stroke::new(t.stroke.hairline, c.border),
                StrokeKind::Inside,
            );
        }
    } else if hovered {
        p.rect_filled(rect, r, c.hover);
    }
    if pressed {
        p.rect_filled(rect, r, c.pressed);
    }
}

fn row_sense(enabled: bool, reach: Reach) -> Sense {
    let s = sense(enabled);
    match reach {
        Reach::Tab => s,
        Reach::List(_) => s - Sense::FOCUSABLE,
    }
}

/// The `more` button of a row: its own id, so the row knows while its menu is open.
fn more_id(row: egui::Id) -> egui::Id {
    row.with("more")
}

/// A chevron of a row.
const CHEVRON: f32 = 12.0;
/// The width of the selected session row's `accent` rail.
const SELECTED_RAIL: f32 = 2.0;

fn ring(reach: Reach, focused_ring: bool) -> bool {
    match reach {
        Reach::Tab => focused_ring,
        Reach::List(current) => current,
    }
}

// ---------------------------------------------------------------------------------------

/// A session in the sidebar: the status glyph, the title and the time of last activity, and
/// a second line (in compact density, in the tooltip instead).
pub struct SessionRow<'a> {
    title: Cow<'a, str>,
    state: SessionState,
    line2: Cow<'a, str>,
    time: Cow<'a, str>,
    project: Cow<'a, str>,
    detail: Option<Cow<'a, str>>,
    /// The session's model, said in the tooltip (not on the row, plan-frontier 4.3).
    model: Cow<'a, str>,
    selected: bool,
    reach: Reach,
    menu: Option<(&'a [MenuEntry<'a>], &'a mut Option<usize>)>,
    preview: Option<Preview>,
    /// The title's letters a search matched (char positions), drawn in `text_strong`.
    matched: &'a [usize],
    /// The session runs in Allow everything: a `warning` ring around its glyph.
    allow_all: bool,
    /// Its live sub-agents: the marker at the end of the second line.
    agents: u32,
}

impl<'a> SessionRow<'a> {
    /// A row with its title, state, second line ("4 turns", built by the sidebar from the
    /// state, ui-spec.md 5.13) and relative time ("2m").
    pub fn new(
        title: impl Into<Cow<'a, str>>,
        state: SessionState,
        line2: impl Into<Cow<'a, str>>,
        time: impl Into<Cow<'a, str>>,
    ) -> Self {
        Self {
            title: title.into(),
            state,
            line2: line2.into(),
            time: time.into(),
            project: Cow::Borrowed(""),
            detail: None,
            model: Cow::Borrowed(""),
            selected: false,
            reach: Reach::Tab,
            menu: None,
            preview: None,
            matched: &[],
            allow_all: false,
            agents: 0,
        }
    }

    /// Its live sub-agents (the plan for parallel sub-agents, 4.6): at the right end of
    /// the second line the `agents` glyph at 12 in `accent`, 3, then the count in `micro`
    /// `text_muted`; before the time in compact density. Drawn while above 0, still. The
    /// row's value says "3 sub-agents working".
    pub fn agents(mut self, live: u32) -> Self {
        self.agents = live;
        self
    }

    /// The session runs in Allow everything: a hairline `warning` ring, the size of an
    /// icon, around its glyph (plan-frontier 3.1.3).
    pub fn allow_all(mut self, on: bool) -> Self {
        self.allow_all = on;
        self
    }

    /// The title's letters the sidebar search matched (char positions): drawn in
    /// `text_strong` (ui-spec.md 6.1.1, Search).
    pub fn matched(mut self, at: &'a [usize]) -> Self {
        self.matched = at;
        self
    }

    /// The project, read by assistive technology after the state.
    pub fn project(mut self, project: impl Into<Cow<'a, str>>) -> Self {
        self.project = project.into();
        self
    }

    /// The state's detail ("edit tests/parser.rs"), read after the state's word.
    pub fn detail(mut self, detail: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.detail = detail.map(Into::into);
        self
    }

    /// The session's model ("local/bonsai-2.5-27b"): its short name is the tooltip's last
    /// line.
    pub fn model(mut self, model: impl Into<Cow<'a, str>>) -> Self {
        self.model = model.into();
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// In a list that has the focus; `current` draws the ring.
    pub fn list_item(mut self, current: bool) -> Self {
        self.reach = Reach::List(current);
        self
    }

    /// The row's context menu, also opened by its `more` button; `chosen` gets the entry.
    pub fn menu(mut self, entries: &'a [MenuEntry<'a>], chosen: &'a mut Option<usize>) -> Self {
        self.menu = Some((entries, chosen));
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }

    /// The second line is `text_muted` whatever the state, except "Needs approval", which
    /// stays `warning`: the glyph carries the state, once (ui-spec.md 5.13).
    fn line2_color(&self, c: &Colors32) -> Color32 {
        match self.state {
            SessionState::NeedsApproval => c.warning,
            _ => c.text_muted,
        }
    }
}

/// A title with the letters at `matched` in `text_strong`, on one line cut to `width`.
fn matched_job(
    look: &crate::ui::theme::Look,
    title: &str,
    matched: &[usize],
    ty: Type,
    ink: egui::Color32,
    width: f32,
) -> egui::text::LayoutJob {
    let plain = look.format(ty, ink);
    let strong = look.format(ty, look.colors().text_strong);
    let mut job = egui::text::LayoutJob::default();
    let mut run = String::new();
    let mut run_on = false;
    for (i, ch) in title.chars().enumerate() {
        let on = matched.contains(&i);
        if on != run_on && !run.is_empty() {
            let f = if run_on {
                strong.clone()
            } else {
                plain.clone()
            };
            job.append(&std::mem::take(&mut run), 0.0, f);
        }
        run_on = on;
        run.push(ch);
    }
    if !run.is_empty() {
        job.append(&run, 0.0, if run_on { strong } else { plain });
    }
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(0.0),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    job
}

/// Between the sub-agents' glyph and their count on a session row.
const MARKER_GAP: f32 = 3.0;

impl Widget for SessionRow<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let compact = look.density == low_view::Density::Compact;
        let h = look.size.session_row;
        let w = ui.available_width();
        let enabled = ui.is_enabled();
        let (rect, resp) = allocate(ui, vec2(w, h), row_sense(enabled, self.reach), None);
        let mut st = state(ui, &resp, enabled, self.preview);
        st.hovered |= enabled && ui.rect_contains_pointer(rect);
        let show_more = self.menu.is_some()
            && (st.hovered
                || ring(self.reach, st.ring)
                || st.focused
                || Menu::is_open(ui.ctx(), more_id(resp.id)));
        // Padding 6 8 6 6 (ui-spec.md 5.13); the second line sits under the first.
        let (top, right, left) = (t.space.sp6, t.space.sp8, t.space.sp6);
        let line1 = look.line(Type::Ui);
        let line1_y = if compact {
            rect.center().y
        } else {
            rect.top() + top + line1 / 2.0
        };
        let more_w = SMALL;
        let mut title_cut = false;
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            paint_row(&p, &look, rect, self.selected, st.hovered, st.pressed);
            if self.selected {
                // The selected session's 2 pt rail in `accent` at its left edge (5.13).
                let rail = Rect::from_min_max(
                    rect.left_top(),
                    pos2(rect.left() + SELECTED_RAIL, rect.bottom()),
                );
                p.rect_filled(rail, theme::corner(SELECTED_RAIL / 2.0), c.accent);
            }
            let glyph_x = rect.left() + left + t.size.fixed.icon / 2.0;
            if self.allow_all {
                p.circle_stroke(
                    pos2(glyph_x, line1_y),
                    t.size.fixed.icon / 2.0 - t.stroke.hairline / 2.0,
                    egui::Stroke::new(t.stroke.hairline, c.warning),
                );
            }
            if let Some(g) = self.state.glyph() {
                icons::paint(
                    &p,
                    g,
                    pos2(glyph_x, line1_y),
                    t.size.fixed.status_glyph,
                    self.state.color(&look),
                );
            }
            let text_x = rect.left() + left + t.size.fixed.icon + t.space.sp8;
            let time_g = look.layout_numbers(
                ui.ctx(),
                self.time.as_ref(),
                Type::Micro,
                c.text_muted,
                Fit::Extend,
            );
            // The sub-agents' marker: the glyph, 3, the count.
            let gs = t.size.fixed.status_glyph;
            let marker = (self.agents > 0).then(|| {
                look.layout_numbers(
                    ui.ctx(),
                    self.agents.to_string(),
                    Type::Micro,
                    c.text_muted,
                    Fit::Extend,
                )
            });
            let marker_w = marker
                .as_ref()
                .map_or(0.0, |g| gs + MARKER_GAP + g.size().x);
            let paint_marker = |right_x: f32, y: f32| {
                if let Some(g) = &marker {
                    let gx = right_x - g.size().x;
                    p.galley(text_pos(gx, y, g.size().y), g.clone(), c.text_muted);
                    icons::paint(
                        &p,
                        icons::Glyph::Agents,
                        pos2(gx - MARKER_GAP - gs / 2.0, y),
                        gs,
                        c.accent,
                    );
                }
            };
            let mut right_w = if show_more { more_w } else { time_g.size().x };
            if compact && marker_w > 0.0 {
                paint_marker(rect.right() - right - right_w - t.space.sp6, line1_y);
                right_w += marker_w + t.space.sp6;
            }
            let title_room = (rect.right() - right - right_w - t.space.sp8 - text_x).max(0.0);
            let (ty, ink) = if self.state == SessionState::Finished {
                (Type::UiStrong, c.text_strong)
            } else if self.selected {
                (Type::UiMedium, c.text_strong)
            } else {
                (Type::Ui, c.text)
            };
            let g = if self.matched.is_empty() {
                look.layout(
                    ui.ctx(),
                    self.title.as_ref(),
                    ty,
                    ink,
                    Fit::Truncate(title_room),
                )
            } else {
                let job = matched_job(&look, &self.title, self.matched, ty, ink, title_room);
                ui.ctx().fonts_mut(|f| f.layout_job(job))
            };
            title_cut = g.elided;
            p.galley(text_pos(text_x, line1_y, g.size().y), g, ink);
            if !show_more {
                p.galley(
                    text_pos(
                        rect.right() - right - time_g.size().x,
                        line1_y,
                        time_g.size().y,
                    ),
                    time_g,
                    c.text_muted,
                );
            }
            if !compact {
                let line2_y = rect.top() + top + line1 + t.space.sp2;
                let mut room = (rect.right() - right - text_x).max(0.0);
                if marker_w > 0.0 {
                    let y = line2_y + look.line(Type::Small) / 2.0;
                    paint_marker(rect.right() - right, y);
                    room = (room - marker_w - t.space.sp8).max(0.0);
                }
                let col = self.line2_color(&c);
                let g = look.layout(
                    ui.ctx(),
                    self.line2.as_ref(),
                    Type::Small,
                    col,
                    Fit::Truncate(room),
                );
                p.galley(pos2(text_x, line2_y), g, col);
            }
            if ring(self.reach, st.ring) {
                focus_ring_inside(&p, rect, t.radius.sm, &look);
            }
        }
        let mut value = vec![self.state.word().to_string()];
        if let Some(d) = &self.detail {
            value.push(d.to_string());
        }

        let agents = low_types::AgentCounts {
            working: self.agents,
            ..Default::default()
        };
        if let Some(working) = agents.working_words().filter(|w| !value.contains(w)) {
            value.push(working);
        }
        if !self.project.is_empty() {
            value.push(self.project.to_string());
        }
        value.push(self.time.to_string());
        let (title, value, selected) = (self.title.to_string(), value.join(", "), self.selected);
        resp.widget_info(|| WidgetInfo {
            label: Some(title.clone()),
            current_text_value: Some(value.clone()),
            enabled,
            ..WidgetInfo::new(Role::Row)
        });
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_selected(selected));
        // A cut title, in compact density the second line, and the model go to the
        // tooltip.
        let model = low_view::app::short_model(self.model.as_ref());
        let tip: Vec<&str> = [
            title_cut.then_some(self.title.as_ref()),
            compact.then_some(self.line2.as_ref()),
            (!model.is_empty()).then_some(model),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !tip.is_empty() {
            tooltip::show(&resp, &tip.join("\n"), None);
        }
        if let Some((entries, chosen)) = self.menu {
            let mut picked = Menu::new(entries)
                .name(names::MORE_ACTIONS)
                .context(ui, &resp);
            if show_more {
                let br = Rect::from_center_size(
                    pos2(rect.right() - right - more_w / 2.0, line1_y),
                    Vec2::splat(more_w),
                );
                let mut child = ui.new_child(UiBuilder::new().max_rect(br));
                let more = child.add(
                    IconButton::new(Icon::More, names::MORE_ACTIONS)
                        .small()
                        .menu()
                        .id(more_id(resp.id)),
                );
                if let Some(k) = Menu::new(entries)
                    .name(names::MORE_ACTIONS)
                    .show(&mut child, &more)
                {
                    picked = Some(k);
                }
            }
            if picked.is_some() {
                *chosen = picked;
            }
        }
        resp
    }
}

// ---------------------------------------------------------------------------------------

/// A project heading in the sidebar: a chevron, the folder's name, and when closed a badge
/// (the sessions that need the user, in `warning`, else how many sessions it has).
pub struct ProjectRow<'a> {
    name: Cow<'a, str>,
    open: &'a mut bool,
    sessions: usize,
    need_you: usize,
    missing: bool,
    new_session: Option<&'a mut bool>,
    menu: Option<(&'a [MenuEntry<'a>], &'a mut Option<usize>)>,
    reach: Reach,
    preview: Option<Preview>,
}

impl<'a> ProjectRow<'a> {
    pub fn new(name: impl Into<Cow<'a, str>>, open: &'a mut bool) -> Self {
        Self {
            name: name.into(),
            open,
            sessions: 0,
            need_you: 0,
            missing: false,
            new_session: None,
            menu: None,
            reach: Reach::Tab,
            preview: None,
        }
    }

    /// How many sessions it has, and how many of them need the user.
    pub fn sessions(mut self, sessions: usize, need_you: usize) -> Self {
        self.sessions = sessions;
        self.need_you = need_you;
        self
    }

    /// Its folder is missing: the `alert` icon in `warning` before the name.
    pub fn missing(mut self, missing: bool) -> Self {
        self.missing = missing;
        self
    }

    /// The `plus` button on hover ("New session in api-server"); `clicked` is set by it.
    pub fn new_session(mut self, clicked: &'a mut bool) -> Self {
        self.new_session = Some(clicked);
        self
    }

    pub fn menu(mut self, entries: &'a [MenuEntry<'a>], chosen: &'a mut Option<usize>) -> Self {
        self.menu = Some((entries, chosen));
        self
    }

    pub fn list_item(mut self, current: bool) -> Self {
        self.reach = Reach::List(current);
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for ProjectRow<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let h = look.size.project_row;
        let w = ui.available_width();
        let enabled = ui.is_enabled();
        let (rect, mut resp) = allocate(ui, vec2(w, h), row_sense(enabled, self.reach), None);
        let mut toggled = resp.clicked();
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let (right_key, left_key) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowRight),
                    i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                )
            });
            toggled |= (right_key && !*self.open) || (left_key && *self.open);
        }
        if toggled {
            *self.open = !*self.open;
            resp.mark_changed();
        }
        let mut st = state(ui, &resp, enabled, self.preview);
        st.hovered |= enabled && ui.rect_contains_pointer(rect);
        let hover_tools = st.hovered
            || st.focused
            || ring(self.reach, st.ring)
            || Menu::is_open(ui.ctx(), more_id(resp.id));
        let pad = t.space.sp4;
        let small_btn = SMALL;
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            paint_row(&p, &look, rect, false, st.hovered, st.pressed);
            let y = rect.center().y;
            let mut x = rect.left() + pad;
            let chev = CHEVRON;
            let icon = if *self.open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            icons::paint(&p, icon, pos2(x + chev / 2.0, y), chev, c.text_muted);
            x += chev + t.space.sp4;
            if self.missing {
                let sz = t.size.fixed.icon_sm;
                icons::paint(&p, Icon::Alert, pos2(x + sz / 2.0, y), sz, c.warning);
                x += sz + t.space.sp4;
            }
            let tools_w = if hover_tools {
                2.0 * small_btn + t.space.sp4
            } else {
                0.0
            };
            let badge = (!*self.open && !hover_tools).then(|| {
                if self.need_you > 0 {
                    Badge::count(self.need_you).warning()
                } else {
                    Badge::count(self.sessions)
                }
            });
            let badge_w = badge
                .as_ref()
                .map_or(0.0, |b| b.size(&look, ui).x + t.space.sp8);
            let room = (rect.right() - pad - tools_w - badge_w - x).max(0.0);
            let g = look.layout(
                ui.ctx(),
                self.name.as_ref(),
                Type::SmallStrong,
                c.text_muted,
                Fit::Truncate(room),
            );
            p.galley(text_pos(x, y, g.size().y), g, c.text_muted);
            if let Some(b) = badge {
                let bs = b.size(&look, ui);
                let br = Rect::from_min_size(pos2(rect.right() - pad - bs.x, y - bs.y / 2.0), bs);
                b.paint(&look, ui, &p, br);
            }
            if ring(self.reach, st.ring) {
                focus_ring_inside(&p, rect, t.radius.sm, &look);
            }
        }
        let label = names::fill(names::PROJECT, &[("name", &self.name)]);
        let need = self.need_you;
        let open = *self.open;
        resp.widget_info(|| WidgetInfo::labeled(Role::Row, enabled, &label));
        ui.ctx().accesskit_node_builder(resp.id, |n| {
            n.set_expanded(open);
            if need > 0 {
                n.set_value(format!("{need} need you"));
            }
        });
        if hover_tools {
            let y = rect.center().y;
            let more_r = Rect::from_center_size(
                pos2(rect.right() - pad - small_btn / 2.0, y),
                Vec2::splat(small_btn),
            );
            let plus_r = more_r.translate(vec2(-(small_btn + t.space.sp4), 0.0));
            if let Some(clicked) = self.new_session {
                let name = format!("New session in {}", self.name);
                let mut child = ui.new_child(UiBuilder::new().max_rect(plus_r));
                if child
                    .add(IconButton::new(Icon::Plus, name).small())
                    .clicked()
                {
                    *clicked = true;
                }
            }
        }
        if let Some((entries, chosen)) = self.menu {
            let mut picked = Menu::new(entries)
                .name(names::MORE_ACTIONS)
                .context(ui, &resp);
            if hover_tools {
                let more_r = Rect::from_center_size(
                    pos2(rect.right() - pad - small_btn / 2.0, rect.center().y),
                    Vec2::splat(small_btn),
                );
                let mut child = ui.new_child(UiBuilder::new().max_rect(more_r));
                let more = child.add(
                    IconButton::new(Icon::More, names::MORE_ACTIONS)
                        .small()
                        .menu()
                        .id(more_id(resp.id)),
                );
                if let Some(k) = Menu::new(entries)
                    .name(names::MORE_ACTIONS)
                    .show(&mut child, &more)
                {
                    picked = Some(k);
                }
            }
            if picked.is_some() {
                *chosen = picked;
            }
        }
        resp
    }
}

/// "Show 7 more" under a project: `row` high, left padding 30, `small` `text_muted`.
pub struct ShowMoreRow<'a> {
    text: Cow<'a, str>,
    preview: Option<Preview>,
}

/// The left padding of "Show n more" (ui-spec.md 5.13 gives 30, off the spacing grid).
const SHOW_MORE_LEFT: f32 = 30.0;

impl<'a> ShowMoreRow<'a> {
    pub fn new(text: impl Into<Cow<'a, str>>) -> Self {
        Self {
            text: text.into(),
            preview: None,
        }
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for ShowMoreRow<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = ui.is_enabled();
        let (rect, resp) = allocate(
            ui,
            vec2(ui.available_width(), look.size.row),
            sense(enabled),
            None,
        );
        let st = state(ui, &resp, enabled, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            paint_row(&p, &look, rect, false, st.hovered, st.pressed);
            let g = look.layout(
                ui.ctx(),
                self.text.as_ref(),
                Type::Small,
                c.text_muted,
                Fit::Truncate(rect.width() - SHOW_MORE_LEFT),
            );
            p.galley(
                text_pos(rect.left() + SHOW_MORE_LEFT, rect.center().y, g.size().y),
                g,
                c.text_muted,
            );
            if st.ring {
                focus_ring_inside(&p, rect, t.radius.sm, &look);
            }
        }
        let text = self.text.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &text));
        resp
    }
}

// ---------------------------------------------------------------------------------------

/// What sits at the right of a navigation row.
pub enum NavTrailing {
    Keys(Keys),
    Badge(Badge),
}

/// A navigation row (the sidebar's foot, the settings navigation): `row` high, an icon 16,
/// the label in `ui`, a badge at the right. A keycap is not drawn at rest (ui-spec.md 5.8):
/// the shortcut is in the row's tooltip, and its keyboard shortcut for assistive
/// technology.
pub struct NavRow<'a> {
    icon: Icon,
    label: Cow<'a, str>,
    selected: bool,
    trailing: Option<NavTrailing>,
    preview: Option<Preview>,
}

impl<'a> NavRow<'a> {
    pub fn new(icon: Icon, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon,
            label: label.into(),
            selected: false,
            trailing: None,
            preview: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn keycap(mut self, keys: impl Into<Keys>) -> Self {
        self.trailing = Some(NavTrailing::Keys(keys.into()));
        self
    }

    pub fn badge(mut self, badge: Badge) -> Self {
        self.trailing = Some(NavTrailing::Badge(badge));
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for NavRow<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = ui.is_enabled();
        let (rect, resp) = allocate(
            ui,
            vec2(ui.available_width(), look.size.row),
            sense(enabled),
            None,
        );
        let st = state(ui, &resp, enabled, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            paint_row(&p, &look, rect, self.selected, st.hovered, st.pressed);
            let ink = if self.selected {
                c.text_strong
            } else if st.hovered {
                c.text
            } else {
                c.text_muted
            };
            let pad = t.space.sp8;
            let y = rect.center().y;
            let icon = t.size.fixed.icon;
            icons::paint(
                &p,
                self.icon,
                pos2(rect.left() + pad + icon / 2.0, y),
                icon,
                ink,
            );
            let x = rect.left() + pad + icon + t.space.sp8;
            let trail_w = match &self.trailing {
                Some(NavTrailing::Badge(b)) => b.size(&look, ui).x + pad,
                Some(NavTrailing::Keys(_)) | None => 0.0,
            };
            let g = look.layout(
                ui.ctx(),
                self.label.as_ref(),
                Type::Ui,
                ink,
                Fit::Truncate((rect.right() - pad - trail_w - x).max(0.0)),
            );
            p.galley(text_pos(x, y, g.size().y), g, ink);
            match &self.trailing {
                Some(NavTrailing::Keys(_)) => {}
                Some(NavTrailing::Badge(b)) => {
                    let bs = b.size(&look, ui);
                    b.paint(
                        &look,
                        ui,
                        &p,
                        Rect::from_min_size(pos2(rect.right() - pad - bs.x, y - bs.y / 2.0), bs),
                    );
                }
                None => {}
            }
            if st.ring {
                focus_ring_inside(&p, rect, t.radius.sm, &look);
            }
        }
        let (label, selected) = (self.label.to_string(), self.selected);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &label));
        let keys = match &self.trailing {
            Some(NavTrailing::Keys(k)) => Some(k),
            _ => None,
        };
        ui.ctx().accesskit_node_builder(resp.id, |n| {
            n.set_selected(selected);
            if let Some(k) = keys {
                n.set_keyboard_shortcut(k.text());
            }
        });
        if let Some(k) = keys {
            super::tooltip::show(&resp, &label, Some(k));
        }
        resp
    }
}

// ---------------------------------------------------------------------------------------

/// How a file changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChange {
    Changed,
    Created,
}

/// A file row (the inspector's Changes): the kind mark, the path cut in the middle, the line
/// counts; `undo` on hover; a `check` once reviewed. Calm (plan-frontier 1.2): the mark is
/// an outlined 14 pt square in `text_muted` with `~` (changed) or `+` (created) in `mono`,
/// and the counts are in the quiet diff colours, in full when hovered or selected.
pub struct FileRow<'a> {
    path: Cow<'a, str>,
    change: FileChange,
    added: u32,
    removed: u32,
    reviewed: bool,
    selected: bool,
    revert: Option<&'a mut bool>,
    reach: Reach,
    preview: Option<Preview>,
    /// What happens to the file, before the counts: "restored", "deleted" (6.9, 6.10).
    state: Option<Cow<'a, str>>,
    /// Drawn in `text_disabled`: the files stay as they are (a rewind of the conversation
    /// only).
    dimmed: bool,
}

/// A file row is 32 high (ui-spec.md 5.13).
const FILE_ROW_H: f32 = 32.0;

impl<'a> FileRow<'a> {
    pub fn new(
        path: impl Into<Cow<'a, str>>,
        change: FileChange,
        added: u32,
        removed: u32,
    ) -> Self {
        Self {
            path: path.into(),
            change,
            added,
            removed,
            reviewed: false,
            selected: false,
            revert: None,
            reach: Reach::Tab,
            preview: None,
            state: None,
            dimmed: false,
        }
    }

    /// What happens to the file, in `small` `text_muted` before the counts.
    pub fn state(mut self, word: impl Into<Cow<'a, str>>) -> Self {
        self.state = Some(word.into());
        self
    }

    /// Everything in `text_disabled`: the row says what would not happen.
    pub fn dimmed(mut self, on: bool) -> Self {
        self.dimmed = on;
        self
    }

    pub fn reviewed(mut self, reviewed: bool) -> Self {
        self.reviewed = reviewed;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The `undo` button on hover ("Revert this file"); `clicked` is set by it.
    pub fn revert(mut self, clicked: &'a mut bool) -> Self {
        self.revert = Some(clicked);
        self
    }

    pub fn list_item(mut self, current: bool) -> Self {
        self.reach = Reach::List(current);
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for FileRow<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = ui.is_enabled();
        let (rect, resp) = allocate(
            ui,
            vec2(ui.available_width(), FILE_ROW_H),
            row_sense(enabled, self.reach),
            None,
        );
        let mut st = state(ui, &resp, enabled, self.preview);
        st.hovered |= enabled && ui.rect_contains_pointer(rect);
        let hover_tools =
            self.revert.is_some() && (st.hovered || st.focused || ring(self.reach, st.ring));
        let (pad_l, pad_r, gap) = (t.space.sp12, t.space.sp8, t.space.sp8);
        let y = rect.center().y;
        let undo_w = SMALL;
        let dim = self.dimmed.then_some(c.text_disabled);
        let (add, del) = if st.hovered || self.selected {
            (c.diff_add, c.diff_del)
        } else {
            (c.diff_add_quiet, c.diff_del_quiet)
        };
        let (add_ink, del_ink) = (dim.unwrap_or(add), dim.unwrap_or(del));
        // A zero count is left out, unless both are zero.
        let both_zero = self.added == 0 && self.removed == 0;
        let added = (self.added > 0 || both_zero).then(|| format!("+{}", self.added));
        let removed = (self.removed > 0 || both_zero).then(|| format!("\u{2212}{}", self.removed));
        let ga = look.layout(
            ui.ctx(),
            added.as_deref().unwrap_or(""),
            Type::CodeSmall,
            add_ink,
            Fit::Extend,
        );
        let gr = look.layout(
            ui.ctx(),
            removed.as_deref().unwrap_or(""),
            Type::CodeSmall,
            del_ink,
            Fit::Extend,
        );
        let gs = self.state.as_deref().map(|w| {
            let ink = dim.unwrap_or(c.text_muted);
            look.layout(ui.ctx(), w, Type::Small, ink, Fit::Extend)
        });
        let state_w = gs.as_ref().map_or(0.0, |g| g.size().x + gap);
        let check_w = if self.reviewed {
            t.size.fixed.status_glyph + gap
        } else {
            0.0
        };
        let between = if added.is_some() && removed.is_some() {
            t.space.sp6
        } else {
            0.0
        };
        let counts_w = ga.size().x + between + gr.size().x;
        let right_w = counts_w + check_w + state_w + if hover_tools { undo_w + gap } else { 0.0 };
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            paint_row(&p, &look, rect, self.selected, st.hovered, st.pressed);
            let mark = t.size.fixed.icon_sm;
            let col = t.size.fixed.icon;
            let mr =
                Rect::from_center_size(pos2(rect.left() + pad_l + col / 2.0, y), vec2(mark, mark));
            let letter = match self.change {
                FileChange::Changed => "~",
                FileChange::Created => "+",
            };
            let ink = dim.unwrap_or(c.text_muted);
            p.rect_stroke(
                mr,
                theme::corner(t.radius.xs),
                egui::Stroke::new(t.stroke.hairline, ink),
                egui::StrokeKind::Inside,
            );
            let mut f = look.format(Type::Micro, ink);
            f.font_id = egui::FontId::monospace(f.font_id.size);
            let g = ui.ctx().fonts_mut(|fonts| {
                fonts.layout_job(egui::text::LayoutJob::single_section(letter.to_string(), f))
            });
            p.galley(mr.center() - g.size() / 2.0, g, ink);
            let x = rect.left() + pad_l + col + gap;
            let room = (rect.right() - pad_r - right_w - gap - x).max(0.0);
            let shown = look.elide_path(ui.ctx(), &self.path, Type::CodeSmall, room);
            let (folders, name) = match shown.rfind('/') {
                Some(i) => shown.split_at(i + 1),
                None => ("", shown.as_str()),
            };
            let mut job = egui::text::LayoutJob::default();
            job.append(
                folders,
                0.0,
                look.format(Type::CodeSmall, dim.unwrap_or(c.text_muted)),
            );
            job.append(
                name,
                0.0,
                look.format(Type::CodeSmall, dim.unwrap_or(c.text)),
            );
            let g = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
            p.galley(text_pos(x, y, g.size().y), g, c.text);
            let mut rx = rect.right() - pad_r;
            if self.reviewed {
                let sz = t.size.fixed.status_glyph;
                icons::paint(&p, Glyph::Check, pos2(rx - sz / 2.0, y), sz, c.text_muted);
                rx -= sz + gap;
            }
            p.galley(
                text_pos(rx - gr.size().x, y, gr.size().y),
                gr.clone(),
                del_ink,
            );
            rx -= gr.size().x + between;
            p.galley(
                text_pos(rx - ga.size().x, y, ga.size().y),
                ga.clone(),
                add_ink,
            );
            rx -= ga.size().x;
            if let Some(g) = gs.clone() {
                rx -= gap;
                let ink = dim.unwrap_or(c.text_muted);
                p.galley(text_pos(rx - g.size().x, y, g.size().y), g, ink);
            }
            if ring(self.reach, st.ring) {
                focus_ring_inside(&p, rect, t.radius.sm, &look);
            }
        }
        let path = self.path.to_string();
        let mut value = vec![
            match self.change {
                FileChange::Changed => "changed".to_string(),
                FileChange::Created => "created".to_string(),
            },
            format!("{} added", self.added),
            format!("{} removed", self.removed),
        ];
        if self.reviewed {
            value.push("reviewed".to_string());
        }
        if let Some(w) = &self.state {
            value.push(w.to_string());
        }
        let (value, selected) = (value.join(", "), self.selected);
        resp.widget_info(|| WidgetInfo {
            label: Some(path.clone()),
            current_text_value: Some(value.clone()),
            enabled,
            ..WidgetInfo::new(Role::Row)
        });
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_selected(selected));
        if hover_tools && let Some(clicked) = self.revert {
            let right = rect.right() - pad_r - counts_w - check_w - state_w - gap - undo_w / 2.0;
            let br = Rect::from_center_size(pos2(right, y), Vec2::splat(undo_w));
            let mut child = ui.new_child(UiBuilder::new().max_rect(br));
            if child
                .add(IconButton::new(Icon::Undo, names::REVERT_FILE).small())
                .clicked()
            {
                *clicked = true;
            }
        }
        resp
    }
}

// ---------------------------------------------------------------------------------------

/// A settings row: in a card, at least `[size] settings_row` high, padding 8 x 12; a label
/// in `ui_medium` and 2 below it a description in `small` `text_muted`; one control at the
/// right.
pub struct SettingsRow<'a> {
    label: Cow<'a, str>,
    description: Option<Cow<'a, str>>,
}

impl<'a> SettingsRow<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            description: None,
        }
    }

    pub fn description(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.description = Some(text.into());
        self
    }

    fn texts(
        &self,
        ui: &Ui,
        look: &Look,
        w: f32,
    ) -> (
        std::sync::Arc<egui::Galley>,
        Option<std::sync::Arc<egui::Galley>>,
        f32,
    ) {
        let c = look.colors();
        let t = look.tokens();
        let l = look.layout(
            ui.ctx(),
            self.label.as_ref(),
            Type::UiMedium,
            c.text,
            Fit::Wrap(w),
        );
        let d = self
            .description
            .as_deref()
            .map(|d| look.layout(ui.ctx(), d, Type::Small, c.text_muted, Fit::Wrap(w)));
        let h = l.size().y + d.as_ref().map_or(0.0, |g| t.space.sp2 + g.size().y);
        (l, d, h)
    }

    /// The row with a control drawn by `control` at its right.
    pub fn show<R>(self, ui: &mut Ui, control: impl FnOnce(&mut Ui) -> R) -> R {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let (px, py) = (t.space.sp12, t.space.sp8);
        let text_w = (w * 0.6).max(w - 2.0 * px - super::FORM_CONTROL_W);
        let (l, d, text_h) = self.texts(ui, &look, text_w);
        let h = (text_h + 2.0 * py).max(look.size.settings_row);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let top = rect.top() + (h - text_h) / 2.0;
        ui.painter()
            .galley(pos2(rect.left() + px, top), l.clone(), c.text);
        if let Some(d) = d {
            ui.painter().galley(
                pos2(rect.left() + px, top + l.size().y + t.space.sp2),
                d,
                c.text_muted,
            );
        }
        let right = Rect::from_min_max(
            pos2(rect.left() + px + text_w, rect.top()),
            pos2(rect.right() - px, rect.bottom()),
        );
        let label = self.label.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(right)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        control(&mut child)
    }

    /// A row whose control is a toggle: the whole row is one target.
    pub fn toggle(self, ui: &mut Ui, on: &mut bool) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let (px, py) = (t.space.sp12, t.space.sp8);
        let toggle = vec2(TOGGLE[0], TOGGLE[1]);
        let text_w = (w - 2.0 * px - toggle.x - t.space.sp16).max(0.0);
        let (l, d, text_h) = self.texts(ui, &look, text_w);
        let h = (text_h + 2.0 * py).max(look.size.settings_row);
        let enabled = ui.is_enabled();
        let (rect, mut resp) = allocate(ui, vec2(w, h), sense(enabled), None);
        if resp.clicked() && enabled {
            *on = !*on;
            resp.mark_changed();
        }
        let st = state(ui, &resp, enabled, None);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let top = rect.top() + (h - text_h) / 2.0;
            p.galley(pos2(rect.left() + px, top), l.clone(), c.text);
            if let Some(d) = d {
                p.galley(
                    pos2(rect.left() + px, top + l.size().y + t.space.sp2),
                    d,
                    c.text_muted,
                );
            }
            let tr = Rect::from_min_size(
                pos2(
                    rect.right() - px - toggle.x,
                    rect.center().y - toggle.y / 2.0,
                ),
                toggle,
            );
            let at = super::toggle::knob_at(ui, resp.id, *on);
            super::toggle::paint_toggle_at(&p, &look, tr, at, enabled, st.hovered);
            if st.ring {
                super::focus_ring(&p, tr, toggle.y / 2.0, &look);
            }
        }
        let (label, v) = (self.label.to_string(), *on);
        resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, v, &label));
        resp
    }
}

// ---------------------------------------------------------------------------------------

/// What leads a list row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leading {
    Icon(Icon),
    /// A radio: the whole row is its target.
    Radio(bool),
    /// A checkbox: the whole row is its target.
    Checkbox(bool),
}

/// A list row (model lists, provider lists, found folders): at least 40 high, padding
/// 6 x 12, 10 between parts, separated by `border_subtle` inside a card.
pub struct ListRow<'a> {
    title: Cow<'a, str>,
    subtitle: Option<Cow<'a, str>>,
    leading: Option<Leading>,
    selected: bool,
    clickable: bool,
    preview: Option<Preview>,
}

/// The least height of a list row and the gap between its parts (ui-spec.md 5.13).
const LIST_MIN_H: f32 = 40.0;
const LIST_GAP: f32 = 10.0;

impl<'a> ListRow<'a> {
    pub fn new(title: impl Into<Cow<'a, str>>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            leading: None,
            selected: false,
            clickable: false,
            preview: None,
        }
    }

    pub fn subtitle(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.subtitle = Some(text.into());
        self
    }

    /// A radio or checkbox makes the whole row its target.
    pub fn leading(mut self, leading: Leading) -> Self {
        if matches!(leading, Leading::Radio(_) | Leading::Checkbox(_)) {
            self.clickable = true;
        }
        self.leading = Some(leading);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn clickable(mut self) -> Self {
        self.clickable = true;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }

    /// The row, with whatever `trailing` draws at its right.
    pub fn show(self, ui: &mut Ui, trailing: impl FnOnce(&mut Ui)) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let (px, py) = (t.space.sp12, t.space.sp6);
        let lead_w = self.leading.map_or(0.0, |_| t.size.fixed.icon + LIST_GAP);
        let text_w = (w * 0.55).max(0.0);
        let title = look.layout(
            ui.ctx(),
            self.title.as_ref(),
            Type::Ui,
            c.text,
            Fit::Truncate(text_w),
        );
        let sub = self.subtitle.as_deref().map(|s| {
            look.layout(
                ui.ctx(),
                s,
                Type::Small,
                c.text_muted,
                Fit::Truncate(text_w),
            )
        });
        let text_h = title.size().y + sub.as_ref().map_or(0.0, |g| t.space.sp2 + g.size().y);
        let h = (text_h + 2.0 * py).max(LIST_MIN_H);
        let enabled = ui.is_enabled();
        let s = if self.clickable {
            sense(enabled)
        } else {
            Sense::hover()
        };
        let (rect, resp) = allocate(ui, vec2(w, h), s, None);
        let st = state(ui, &resp, enabled && self.clickable, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            if self.clickable || self.selected {
                let r = theme::corner(0.0);
                if self.selected {
                    p.rect_filled(rect, r, c.selected);
                } else if st.hovered {
                    p.rect_filled(rect, r, c.hover);
                }
            }
            let y = rect.center().y;
            let lx = rect.left() + px;
            let lead = pos2(lx + BOX / 2.0, y);
            match self.leading {
                Some(Leading::Icon(i)) => {
                    icons::paint(&p, i, lead, t.size.fixed.icon, c.text_muted)
                }
                Some(Leading::Radio(on)) => paint_radio(&p, &c, lead, on, enabled, st.hovered),
                Some(Leading::Checkbox(on)) => {
                    let b = Rect::from_center_size(lead, vec2(BOX, BOX));
                    paint_box(&p, &look, b, on, false, enabled, st.hovered);
                }
                None => {}
            }
            let tx = lx + lead_w;
            let top = rect.top() + (h - text_h) / 2.0;
            p.galley(pos2(tx, top), title.clone(), c.text);
            if let Some(g) = sub {
                p.galley(
                    pos2(tx, top + title.size().y + t.space.sp2),
                    g,
                    c.text_muted,
                );
            }
            if st.ring {
                focus_ring_inside(&p, rect, 0.0, &look);
            }
        }
        let right = Rect::from_min_max(
            pos2(rect.left() + px + lead_w + text_w, rect.top()),
            pos2(rect.right() - px, rect.bottom()),
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(right)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        trailing(&mut child);
        let title = self.title.to_string();
        let role = match self.leading {
            Some(Leading::Radio(_)) => Role::RadioButton,
            Some(Leading::Checkbox(_)) => Role::CheckBox,
            _ => Role::Row,
        };
        let on = match self.leading {
            Some(Leading::Radio(on)) | Some(Leading::Checkbox(on)) => Some(on),
            _ => None,
        };
        resp.widget_info(|| {
            let mut info = WidgetInfo::labeled(role, enabled, &title);
            info.selected = on;
            info
        });
        resp
    }
}
