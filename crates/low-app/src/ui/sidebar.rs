//! The sidebar (ui-spec.md 6.1.1): "New session" and the search field at the top, the
//! list of projects and their sessions, and at the foot the way to the model manager and
//! settings.
//!
//! The list is one Tab stop (7.2): Up and Down move across projects, Enter opens a
//! session or folds a project, Right and Left open and close a project, Delete archives a
//! session (Backspace on macOS), and the menu key or Shift+F10 opens the row's menu. Rows
//! are drawn only while they are in view (10.1). Each row's second line and time come from
//! the model ([`low_view::app::SessionEntry`]); the row itself is `widgets::SessionRow`.

use super::UiCache;
use super::a11y::names;
use super::frame::{self, Ask};
use super::icons::Icon;
use super::intro;
use super::theme::{self, Fit, Type, look};
use super::widgets::{
    self, Button, IconButton, Menu, MenuEntry, MenuItem, ProjectRow, SessionRow, SessionState,
    ShowMoreRow, Skeleton, TextField,
};
use egui::os::OperatingSystem;
use egui::{
    EventFilter, Id, Key, KeyboardShortcut, Modifiers, Rect, Response, Role, Sense, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use low_types::{PermissionMode, Project, ProjectId, SessionId};
use low_view::app::{AppModel, ProjectEntry, RowState, SessionEntry, SidebarFilter, UiAction};
use low_view::brand::Light;
use low_view::tokens::Tokens;
use std::collections::HashMap;

/// The id of the search field's text, to give it focus (Mod+Shift+F).
pub fn search_id() -> Id {
    Id::unique("low-sidebar-search")
}

/// The id of the list, the sidebar's one Tab stop for its rows.
pub fn list_id() -> Id {
    Id::unique("low-sidebar-list")
}

/// A row of the list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    Project(ProjectId),
    Session(SessionId),
    More(ProjectId),
}

/// What the sidebar keeps between frames.
#[derive(Default)]
struct SidebarCache {
    /// Sessions shown under each project ("Show 7 more" reveals 10 more each time).
    shown: HashMap<ProjectId, usize>,
    /// The list's current row while it has the focus.
    current: Option<RowKey>,
    /// Give the search field the focus on the next frame.
    focus_search: bool,
}

/// Ask for the search field to take the focus when the sidebar is next drawn.
pub fn focus_search(cache: &mut UiCache) {
    cache.get::<SidebarCache>().focus_search = true;
}

/// The nine states of the model, as the widget draws them.
pub fn state(s: RowState) -> SessionState {
    match s {
        RowState::Idle => SessionState::Idle,
        RowState::Starting => SessionState::Starting,
        RowState::Running => SessionState::Running,
        RowState::NeedsApproval => SessionState::NeedsApproval,
        RowState::Asked => SessionState::Asked,
        RowState::Failed => SessionState::Failed,
        RowState::Finished => SessionState::Finished,
        RowState::Queued => SessionState::Queued,
        RowState::Disconnected => SessionState::Disconnected,
    }
}

/// A shortcut with Mod, as keycaps on this platform.
fn mod_keys(ui: &Ui, key: Key) -> widgets::Keys {
    widgets::Keys::of_os(
        KeyboardShortcut::new(Modifiers::COMMAND, key),
        ui.ctx().os(),
    )
}

/// Draw the sidebar into `ui`, the pane's region.
pub fn show(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let s = &look.size;
    let pad = t.space.sp8;
    let full = ui.max_rect();
    let foot_h = super::sidebar_foot::height(ui, model);
    let brand = Rect::from_min_size(full.min, vec2(full.width(), BRAND_ROW));
    let top_h = BRAND_ROW + pad + s.control + t.space.sp8 + s.control;
    let top = Rect::from_min_max(
        pos2(full.left() + pad, brand.bottom() + pad),
        pos2(full.right() - pad, full.top() + top_h),
    );
    let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - foot_h), full.max);
    let list = Rect::from_min_max(
        pos2(full.left(), top.bottom()),
        pos2(full.right(), foot.top()),
    );
    ui.scope_builder(UiBuilder::new().max_rect(brand), |ui| brand_row(ui, model));
    ui.scope_builder(UiBuilder::new().max_rect(top), |ui| {
        top_part(ui, model, cache, out)
    });
    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
        list_part(ui, model, cache, out)
    });
    ui.scope_builder(UiBuilder::new().max_rect(foot), |ui| {
        foot_part(ui, model, out)
    });
}

/// The brand row's height (ui-spec.md 6.1.1).
const BRAND_ROW: f32 = 36.0;

/// The brand row at the top: the mark and the wordmark "low", drawn from the brand's
/// vectors, the mark's hole the app's status light (ui-spec.md 6.1.1): a ring at rest,
/// filled in `accent` while a session works, `warning` when one needs the user, `error`
/// after a failure not yet seen. Its accessible name is "LOW" and its value the light in
/// words. While the launch animation docks into it, the animation draws the mark.
fn brand_row(ui: &mut Ui, model: &AppModel) {
    let look = look(ui);
    let c = look.colors();
    let rect = ui.max_rect();
    let resp = ui.allocate_rect(rect, Sense::hover());
    let pad = look.tokens().space.sp8;
    let centre = pos2(rect.left() + pad + BRAND_MARK / 2.0, rect.center().y);
    // The icon's box: the mark's 16 grid at 20 pt, on whole pixels as the icon draws it.
    let ppp = ui.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let origin = pos2(
        snap(centre.x - BRAND_MARK / 2.0),
        snap(centre.y - BRAND_MARK / 2.0),
    );
    intro::set_dock(ui.ctx(), origin, BRAND_MARK);
    if !intro::hides_brand(ui.ctx()) {
        let place = intro::Place {
            origin,
            scale: BRAND_MARK / 16.0,
        };
        super::icons::paint(ui.painter(), Icon::Logo, centre, BRAND_MARK, c.text_strong);
        intro::paint_wordmark(ui.painter(), place, c.text_strong);
        if let Some(light) = light_color(model.brand_light(), &c) {
            intro::paint_light(ui.painter(), place, light);
        }
    }
    let value = model.brand_light().words();
    resp.widget_info(|| WidgetInfo {
        label: Some(names::BRAND.to_string()),
        current_text_value: value.clone(),
        ..WidgetInfo::new(Role::Status)
    });
}

/// The brand mark's width in the brand row.
const BRAND_MARK: f32 = 20.0;

/// The colour the brand row's light is filled with, `None` at rest (a ring).
pub fn light_color(light: Light, c: &theme::Colors32) -> Option<egui::Color32> {
    match light {
        Light::Rest => None,
        Light::Working(_) => Some(c.accent),
        Light::NeedsYou(_) => Some(c.warning),
        Light::Failed(_) => Some(c.error),
    }
}

fn top_part(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    ui.spacing_mut().item_spacing.y = t.space.sp8;
    let new = Button::new(names::NEW_SESSION)
        .icon(Icon::Plus)
        .keycap(mod_keys(ui, Key::N))
        .full_width()
        .left_aligned()
        .enabled(!model.engine.is_down());
    if ui.add(new).clicked() {
        out.push(UiAction::NewSession(None));
    }
    // The search field, and the filter button at its right.
    let side = look.size.control;
    let gap = t.space.sp4;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::hover());
    let field_rect = Rect::from_min_max(row.min, pos2(row.right() - side - gap, row.bottom()));
    let button_rect = Rect::from_min_max(pos2(row.right() - side, row.top()), row.max);
    let mut q = model.search.clone();
    let field = ui
        .scope_builder(UiBuilder::new().max_rect(field_rect), |ui| {
            ui.add(
                TextField::new(&mut q, names::SEARCH_SESSIONS)
                    .search()
                    .placeholder(names::SEARCH_SESSIONS)
                    .id(search_id()),
            )
        })
        .inner;
    if q != model.search {
        out.push(UiAction::Search(q));
    }
    ui.scope_builder(UiBuilder::new().max_rect(button_rect), |ui| {
        filter_menu(ui, model, out)
    });
    let c = cache.get::<SidebarCache>();
    if std::mem::take(&mut c.focus_search) {
        field.request_focus();
    }
}

/// The filter button and its menu (ui-spec.md 6.1.1): "Group by project" or "Most recent
/// first", and "Show archived".
fn filter_menu(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let f = model.sidebar_filter;
    let button = ui.add(IconButton::new(Icon::Filter, names::FILTER_SESSIONS).menu());
    let words = model.sidebar_filter_words();
    ui.ctx()
        .accesskit_node_builder(button.id, |n| n.set_value(words));
    let entries = [
        MenuEntry::item("Group by project"),
        MenuEntry::item("Most recent first"),
        MenuEntry::Separator,
        MenuEntry::item("Show archived"),
    ];
    let picked = Menu::new(&entries)
        .name(names::FILTER_SESSIONS)
        .current(Some(usize::from(f.recent_first)))
        .checked(3, f.show_archived)
        .show(ui, &button);
    let want = match picked {
        Some(0) => SidebarFilter {
            recent_first: false,
            ..f
        },
        Some(1) => SidebarFilter {
            recent_first: true,
            ..f
        },
        Some(3) => SidebarFilter {
            show_archived: !f.show_archived,
            ..f
        },
        _ => f,
    };
    if want != f {
        out.push(UiAction::SetSidebarFilter(want));
    }
}

/// A line of `small` `text_muted` text in the list ("No projects yet").
fn note(ui: &mut Ui, text: &str, indent: f32) -> Response {
    let look = look(ui);
    let c = look.colors();
    let w = ui.available_width();
    let g = look.layout(
        ui.ctx(),
        text,
        Type::Small,
        c.text_muted,
        Fit::Truncate((w - indent).max(0.0)),
    );
    let (rect, resp) = ui.allocate_exact_size(vec2(w, look.size.row), Sense::hover());
    ui.painter().galley(
        widgets_text_pos(rect.left() + indent, rect.center().y, g.size().y),
        g,
        c.text_muted,
    );
    let text = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    resp
}

fn widgets_text_pos(x: f32, y: f32, h: f32) -> egui::Pos2 {
    pos2(x, y - h / 2.0)
}

/// One item of the list, with its height.
enum Item<'a> {
    Project(&'a ProjectEntry<'a>),
    Session(&'a Project, &'a SessionEntry),
    More(&'a ProjectEntry<'a>, usize),
    NoSessions,
    Loading,
    Gap,
}

impl Item<'_> {
    fn key(&self) -> Option<RowKey> {
        match self {
            Item::Project(p) => Some(RowKey::Project(p.project.id.clone())),
            Item::Session(_, s) => Some(RowKey::Session(s.id.clone())),
            Item::More(p, _) => Some(RowKey::More(p.project.id.clone())),
            _ => None,
        }
    }
}

/// The left padding of "No sessions yet" (ui-spec.md 6.1.1 gives 30, off the grid).
const NOTE_INDENT: f32 = 30.0;

fn items<'a>(
    entries: &'a [ProjectEntry<'a>],
    recent: Option<&'a [(&'a Project, SessionEntry)]>,
    shown: &HashMap<ProjectId, usize>,
    searching: bool,
    heights: &Heights,
) -> Vec<(Item<'a>, f32)> {
    let limits = &Tokens::get().limits;
    let mut v = Vec::new();
    // "Most recent first": one list of sessions, no project headings.
    if let Some(recent) = recent {
        for (p, s) in recent {
            v.push((Item::Session(p, s), heights.session));
        }
        return v;
    }
    for (i, p) in entries.iter().enumerate() {
        if i > 0 {
            v.push((Item::Gap, heights.project_gap));
        }
        v.push((Item::Project(p), heights.project));
        if p.collapsed {
            continue;
        }
        v.push((Item::Gap, heights.heading_gap));
        if p.loading && p.sessions.is_empty() {
            v.push((Item::Loading, heights.loading));
            continue;
        }
        if p.sessions.is_empty() {
            v.push((Item::NoSessions, heights.row));
            continue;
        }
        // At most five at first, and always the one on screen.
        let mut n = shown
            .get(&p.project.id)
            .copied()
            .unwrap_or(limits.sessions_per_project);
        if let Some(active) = p.sessions.iter().position(|s| s.active) {
            n = n.max(active + 1);
        }
        if searching {
            n = p.sessions.len();
        }
        for s in p.sessions.iter().take(n) {
            v.push((Item::Session(p.project, s), heights.session));
        }
        let rest = p.sessions.len().saturating_sub(n);
        if rest > 0 {
            v.push((Item::More(p, rest.min(limits.sessions_more)), heights.row));
        }
    }
    v
}

struct Heights {
    project: f32,
    session: f32,
    row: f32,
    loading: f32,
    heading_gap: f32,
    project_gap: f32,
}

/// A session row's menu (7.5); an archived session's has "Unarchive" and no "Rename".
fn session_menu<'a>(archived: bool) -> Vec<MenuEntry<'a>> {
    if archived {
        return vec![
            MenuEntry::item("Open"),
            MenuEntry::item("Copy resume command"),
            MenuEntry::item("Unarchive"),
        ];
    }
    vec![
        MenuEntry::item("Open"),
        MenuEntry::item("Rename"),
        MenuEntry::item("Copy resume command"),
        MenuEntry::item("Fork"),
        MenuEntry::item("Archive"),
    ]
}

/// What a scratch project's heading says (F5-08): its sessions have no project.
pub const NO_PROJECT: &str = "No project";

fn project_menu<'a>(pinned: bool) -> Vec<MenuEntry<'a>> {
    vec![
        MenuEntry::item("New session here"),
        MenuEntry::item("Show in the file manager"),
        MenuEntry::item("Copy path"),
        MenuEntry::item(if pinned { "Unpin" } else { "Pin" }),
        MenuEntry::Separator,
        MenuItem::new("Remove from LOW…").destructive().into(),
    ]
}

/// What a session row's menu item does.
fn session_choice(p: &ProjectId, s: &SessionEntry, k: usize) -> Option<Chosen> {
    if s.archived {
        return Some(match k {
            0 => Chosen::Act(UiAction::SelectSession {
                project: p.clone(),
                id: s.id.clone(),
            }),
            1 => Chosen::Act(UiAction::CopyResumeCommand(s.id.clone())),
            2 => Chosen::Act(UiAction::UnarchiveSession {
                project: p.clone(),
                id: s.id.clone(),
            }),
            _ => return None,
        });
    }
    Some(match k {
        0 => Chosen::Act(UiAction::SelectSession {
            project: p.clone(),
            id: s.id.clone(),
        }),
        1 => Chosen::Rename(p.clone(), s.id.clone()),
        2 => Chosen::Act(UiAction::CopyResumeCommand(s.id.clone())),
        // A copy of the whole session, listed first and opened (F5-08).
        3 => Chosen::Act(UiAction::ForkSession {
            id: s.id.clone(),
            at: None,
        }),
        4 => Chosen::Archive(s.id.clone()),
        _ => return None,
    })
}

/// What a row asked for.
enum Chosen {
    Act(UiAction),
    Rename(ProjectId, SessionId),
    Archive(SessionId),
    Remove(ProjectId),
}

fn project_choice(e: &ProjectEntry<'_>, k: usize) -> Option<Chosen> {
    let p = e.project.id.clone();
    Some(match k {
        0 => Chosen::Act(UiAction::NewSession(Some(p))),
        1 => Chosen::Act(UiAction::RevealProject(p)),
        2 => Chosen::Act(UiAction::CopyPath(p)),
        3 => Chosen::Act(UiAction::PinProject {
            project: p,
            pinned: !e.project.pinned,
        }),
        5 => Chosen::Remove(p),
        _ => return None,
    })
}

fn act(chosen: Chosen, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    match chosen {
        Chosen::Act(a) => out.push(a),
        Chosen::Rename(project, id) => {
            if model.active.as_ref() != Some(&id) {
                out.push(UiAction::SelectSession {
                    project,
                    id: id.clone(),
                });
            }
            super::header::rename(cache, &id, &model.title(&id));
        }
        Chosen::Archive(id) => frame::archive(model, cache, id, out),
        Chosen::Remove(p) => frame::ask(cache, Ask::RemoveProject(p)),
    }
}

fn list_part(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let pad = t.space.sp8;
    let entries = model.sidebar();
    let searching = !model.search.trim().is_empty();
    let rect = ui.max_rect();
    // The list itself: one Tab stop, the parent of its rows.
    let list = ui.interact(rect, list_id(), Sense::focusable_noninteractive());
    list.widget_info(|| WidgetInfo::labeled(Role::List, true, names::SESSIONS));
    let focused = list.has_focus();
    if entries.is_empty() {
        let inner = rect.shrink(pad);
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .accessibility_parent(list_id()),
            |ui| {
                if searching {
                    note(
                        ui,
                        &format!("No sessions match '{}'", model.search.trim()),
                        0.0,
                    );
                } else if model.projects_loaded {
                    note(ui, "No projects yet", 0.0);
                    if ui.add(Button::new("Add a project").ghost()).clicked() {
                        out.push(UiAction::AddProject);
                    }
                }
            },
        );
        return;
    }
    let heights = Heights {
        project: look.size.project_row,
        session: look.size.session_row,
        row: look.size.row,
        loading: 4.0 * 12.0 + 3.0 * t.space.sp8,
        heading_gap: t.space.sp2,
        project_gap: 10.0,
    };
    let shown = cache.get::<SidebarCache>().shown.clone();
    let recent = model
        .sidebar_filter
        .recent_first
        .then(|| model.sidebar_recent());
    let items = items(&entries, recent.as_deref(), &shown, searching, &heights);
    let archived: Vec<&SessionId> = entries
        .iter()
        .flat_map(|p| &p.sessions)
        .filter(|s| s.archived)
        .map(|s| &s.id)
        .collect();
    let keys: Vec<RowKey> = items.iter().filter_map(|(i, _)| i.key()).collect();
    // Keys, while the list has the focus.
    let mut current = cache.get::<SidebarCache>().current.clone();
    if focused && current.as_ref().is_none_or(|k| !keys.contains(k)) {
        current = entries
            .iter()
            .flat_map(|p| &p.sessions)
            .find(|s| s.active)
            .map(|s| RowKey::Session(s.id.clone()))
            .or_else(|| keys.first().cloned());
    }
    let mut activate = false;
    let mut menu_key = false;
    let mut archive_key = false;
    let mut open_key: Option<bool> = None;
    let mut moved = false;
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                list_id(),
                EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        let mac = ui.ctx().os() == OperatingSystem::Mac;
        let (up, down, home, end, enter, space, right, left, del, shift_f10) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Home),
                i.consume_key(Modifiers::NONE, Key::End),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Space),
                i.consume_key(Modifiers::NONE, Key::ArrowRight),
                i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                i.consume_key(
                    Modifiers::NONE,
                    if mac { Key::Backspace } else { Key::Delete },
                ),
                i.consume_key(Modifiers::SHIFT, Key::F10),
            )
        });
        let at = current
            .as_ref()
            .and_then(|k| keys.iter().position(|x| x == k));
        let step = |d: isize| -> Option<RowKey> {
            let n = keys.len() as isize;
            let i = at.map_or(0, |i| (i as isize + d).clamp(0, n - 1));
            keys.get(i as usize).cloned()
        };
        if up {
            current = step(-1);
            moved = true;
        }
        if down {
            current = step(1);
            moved = true;
        }
        if home {
            current = keys.first().cloned();
            moved = true;
        }
        if end {
            current = keys.last().cloned();
            moved = true;
        }
        activate = enter || space;
        menu_key = shift_f10;
        archive_key = del;
        if right {
            open_key = Some(true);
        }
        if left {
            open_key = Some(false);
        }
    }
    let ring = focused && theme::focus_visible(ui.ctx());
    let mut chosen: Option<Chosen> = None;
    let mut more: Option<ProjectId> = None;
    let mut row_rects: Vec<(RowKey, Rect, Id)> = Vec::new();
    let inner = Rect::from_min_max(
        pos2(rect.left() + pad, rect.top()),
        pos2(rect.right() - pad, rect.bottom()),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .accessibility_parent(list_id()),
        |ui| {
            let area = widgets::scroll::vertical("low-sidebar-scroll");
            widgets::scroll::show(ui, area, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let total: f32 = items.iter().map(|(_, h)| h).sum::<f32>() + 2.0 * pad;
                let top = ui.min_rect().top() + pad;
                let w = ui.available_width();
                let (all, _) = ui.allocate_exact_size(vec2(w, total), Sense::hover());
                let clip = ui.clip_rect();
                let mut y = top;
                for (item, h) in &items {
                    let r = Rect::from_min_size(pos2(all.left(), y), vec2(w, *h));
                    y += h;
                    let key = item.key();
                    if moved && key.is_some() && key == current {
                        ui.scroll_to_rect(r, None);
                    }
                    if !r.intersects(clip) && !(moved && key == current) {
                        continue;
                    }
                    let is_current = ring && key.is_some() && key == current;
                    let mut row = ui.new_child(UiBuilder::new().max_rect(r));
                    match item {
                        Item::Gap => {}
                        Item::Loading => {
                            row.add(Skeleton::lines(4).loading());
                        }
                        Item::NoSessions => {
                            note(&mut row, "No sessions yet", NOTE_INDENT);
                        }
                        Item::Project(e) => {
                            let mut open = !e.collapsed;
                            let mut plus = false;
                            let mut pick = None;
                            let entries = project_menu(e.project.pinned);
                            // A scratch folder is no project of the user's.
                            let name = if e.project.scratch {
                                NO_PROJECT
                            } else {
                                e.project.name.as_str()
                            };
                            let resp = row.add(
                                ProjectRow::new(name, &mut open)
                                    .sessions(e.sessions.len(), e.need_you)
                                    .new_session(&mut plus)
                                    .menu(&entries, &mut pick)
                                    .list_item(is_current),
                            );
                            if open == e.collapsed {
                                out.push(UiAction::ToggleProject(e.project.id.clone()));
                            }
                            if plus {
                                out.push(UiAction::NewSession(Some(e.project.id.clone())));
                            }
                            if let Some(k) = pick {
                                chosen = project_choice(e, k);
                            }
                            if let Some(k) = key.clone() {
                                row_rects.push((k, r, resp.id));
                            }
                        }
                        Item::Session(p, s) => {
                            let entries = session_menu(s.archived);
                            let mut pick = None;
                            let line2 = s.line2_with(model.facts.get(&s.id));
                            let time = s.time(model.clock);
                            let resp = row.add(
                                SessionRow::new(s.title.as_str(), state(s.state), line2, time)
                                    .matched(&s.matched)
                                    .project(if p.scratch {
                                        NO_PROJECT
                                    } else {
                                        p.name.as_str()
                                    })
                                    .detail(s.detail.as_deref())
                                    .model(s.model.as_str())
                                    .allow_all(s.mode == PermissionMode::AllowAll)
                                    .agents(model.agents.get(&s.id).copied().unwrap_or(0))
                                    .selected(s.active)
                                    .list_item(is_current)
                                    .menu(&entries, &mut pick),
                            );
                            if resp.clicked() {
                                out.push(UiAction::SelectSession {
                                    project: p.id.clone(),
                                    id: s.id.clone(),
                                });
                            }
                            if let Some(k) = pick {
                                chosen = session_choice(&p.id, s, k);
                            }
                            if let Some(k) = key.clone() {
                                row_rects.push((k, r, resp.id));
                            }
                        }
                        Item::More(p, n) => {
                            let resp = row.add(ShowMoreRow::new(format!("Show {n} more")));
                            if resp.clicked() {
                                more = Some(p.project.id.clone());
                            }
                            if let Some(k) = key.clone() {
                                row_rects.push((k, r, resp.id));
                            }
                        }
                    }
                }
            });
        },
    );
    // What the keys asked of the current row.
    if let Some(k) = current.clone() {
        let row = row_rects.iter().find(|(x, _, _)| *x == k);
        match &k {
            RowKey::Session(id) => {
                let project = model.project_of(id).cloned();
                if activate && let Some(project) = project.clone() {
                    out.push(UiAction::SelectSession {
                        project,
                        id: id.clone(),
                    });
                }
                // An archived session is archived already.
                if archive_key && !archived.contains(&id) {
                    frame::archive(model, cache, id.clone(), out);
                }
            }
            RowKey::Project(p) => {
                let collapsed = model.collapsed.contains(p);
                let toggle = activate
                    || open_key == Some(true) && collapsed
                    || open_key == Some(false) && !collapsed;
                if toggle {
                    out.push(UiAction::ToggleProject(p.clone()));
                }
            }
            RowKey::More(p) => {
                if activate {
                    more = Some(p.clone());
                }
            }
        }
        if menu_key && let Some((_, r, id)) = row {
            widgets::Menu::open_at(ui.ctx(), *id, r.center());
            ui.ctx().request_repaint();
        }
    }
    let c = cache.get::<SidebarCache>();
    if focused {
        c.current = current;
    }
    if let Some(p) = more {
        let limits = &Tokens::get().limits;
        let n = c.shown.entry(p).or_insert(limits.sessions_per_project);
        *n += limits.sessions_more;
    }
    if let Some(ch) = chosen {
        act(ch, model, cache, out);
    }
}

fn foot_part(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    super::sidebar_foot::sidebar_foot(ui, model, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::Look;
    use low_view::theme::low_dark;

    #[test]
    fn the_brand_light_is_a_ring_at_rest_and_filled_by_state() {
        let c = Look::new(&low_dark()).colors();
        assert_eq!(light_color(Light::Rest, &c), None);
        assert_eq!(light_color(Light::Working(2), &c), Some(c.accent));
        assert_eq!(light_color(Light::NeedsYou(1), &c), Some(c.warning));
        assert_eq!(light_color(Light::Failed(1), &c), Some(c.error));
    }
}
