//! The window's frame (ui-spec.md 4): the route on screen, the four regions of the
//! workspace, drawers in narrow windows, the order of overlays and the app's global keys.
//!
//! [`frame`] draws from the [`AppModel`] and returns what the user did as [`UiAction`]s;
//! it never changes the model. The screens it places are functions of the same shape,
//! `fn x(ui, &AppModel, &mut UiCache, &mut Vec<UiAction>)`: [`sidebar::show`],
//! [`header::show`], [`banners`], [`toasts::show`], [`failure::show`]. The session on
//! screen is drawn by its own [`SessionUi`] in the chat area.
//!
//! Regions, in the order they are laid out (and so the order Tab visits them):
//!
//! 1. the app banner, across the window;
//! 2. the sidebar, docked at the left (its drawer, in a narrow window, comes later);
//! 3. the inspector's room at the right (its contents are drawn last, after the chat
//!    area, so Tab reaches it after the composer, ui-spec.md 7.2);
//! 4. the header band over the chat area, sharing its bottom line with the inspector's
//!    tab bar;
//! 5. drawers, over everything but floating surfaces, above `scrim`;
//! 6. the session banner and the chat area.
//!
//! Esc closes the topmost of: a tooltip, menu or popover, a dialog (they take it
//! themselves), the newest toast, a drawer; then leaves a route other than the
//! workspace; only then does it reach the session (4.3, 7.1).

use super::a11y::names;
use super::icons::Icon;
use super::inspector::{self, InspectorAction, InspectorInput, InspectorUi};
use super::theme::{self, Look, look};
use super::widgets::{
    Badge, Dialog, DialogAction, DialogOutcome, EmptyState, IconButton, Keys, Menu, NavRow,
    Skeleton, Tab, Tabs,
};
use super::{UiCache, banners, failure, header, pages, palette, panes, sidebar, switcher, toasts};
use crate::session_ui::SessionUi;
use egui::os::OperatingSystem;
use egui::{CentralPanel, Context, Frame, Key, KeyboardShortcut, Modifiers, Popup, Ui, UiBuilder};
use low_types::{ProjectId, SessionId};
use low_view::app::{
    AppModel, InspectorTab, ModelsView, Route, SettingsSection, Starting, UiAction,
};
use low_view::group::{Pane, PaneShown};
use low_view::{Theme, tokens::Tokens};

/// The session on screen: its view, what its inspector keeps, and what the user did in the
/// inspector, for the shell to carry out (operations go to the session's engine).
pub struct OnScreen<'a> {
    pub view: &'a mut SessionUi,
    pub inspector: &'a mut InspectorUi,
    pub actions: &'a mut Vec<InspectorAction>,
}

/// The model's inspector tab as the inspector names it.
fn inspector_tab(t: InspectorTab) -> inspector::InspectorTab {
    match t {
        InspectorTab::Changes => inspector::InspectorTab::Changes,
        InspectorTab::Plan => inspector::InspectorTab::Plan,
        InspectorTab::Context => inspector::InspectorTab::Context,
        InspectorTab::Model => inspector::InspectorTab::Model,
    }
}

/// The inspector's tab as the model keeps it.
pub fn model_tab(t: inspector::InspectorTab) -> InspectorTab {
    match t {
        inspector::InspectorTab::Changes => InspectorTab::Changes,
        inspector::InspectorTab::Plan => InspectorTab::Plan,
        inspector::InspectorTab::Context => InspectorTab::Context,
        inspector::InspectorTab::Model => InspectorTab::Model,
    }
}

/// A question the frame asks before acting (ui-spec.md 4.3: archiving a working session,
/// removing a project).
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Archive(SessionId),
    RemoveProject(ProjectId),
}

#[derive(Default)]
struct Asking(Option<Ask>);

/// Ask before acting; the dialog shows until answered.
pub fn ask(cache: &mut UiCache, a: Ask) {
    cache.get::<Asking>().0 = Some(a);
}

/// Archive a session, asking first when it is working (ui-spec.md 7.8).
pub fn archive(model: &AppModel, cache: &mut UiCache, id: SessionId, out: &mut Vec<UiAction>) {
    if model.status(&id).is_active() {
        ask(cache, Ask::Archive(id));
    } else {
        out.push(UiAction::ArchiveSession(id));
    }
}

/// Whether a floating surface is open that takes Esc first: a menu, a popover or tooltip,
/// a dialog or the palette.
fn floating_open(ctx: &Context) -> bool {
    Menu::any_open(ctx) || Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some())
}

/// The app's global keys (ui-spec.md 7.1, marked G), taken before any widget sees them:
/// a focused composer would otherwise insert the Tab of Ctrl+Tab.
pub fn shortcuts(ctx: &Context, model: &AppModel, cache: &mut UiCache) -> Vec<UiAction> {
    let mut out = Vec::new();
    if ctx.memory(|m| m.top_modal_layer().is_some()) {
        return out;
    }
    let mac = ctx.os() == OperatingSystem::Mac;
    let cmd = Modifiers::COMMAND;
    let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
    let inspector = header::inspector_keys(ctx.os());
    let key = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
    // Most specific first: Ctrl+Shift+B also matches Ctrl+B.
    if ctx.input_mut(|i| i.consume_shortcut(&inspector)) {
        out.push(UiAction::ToggleInspector);
    }
    if key(cmd, Key::B) {
        out.push(UiAction::ToggleSidebar);
    }
    if inspector::take_changes_key(ctx) {
        out.push(UiAction::ShowChanges);
    }
    if key(Modifiers::NONE, Key::F2) {
        out.push(UiAction::ToggleView);
    }
    // Ctrl+Tab is the switcher's (`switcher::keys`).
    if key(cmd_shift, Key::N) {
        // The palette, on the projects.
        out.push(UiAction::Invoke(low_view::keymap::Action::NewSessionIn));
    }
    if key(cmd, Key::N) {
        out.push(UiAction::NewSession(None));
    }
    if key(cmd_shift, Key::F) {
        if !model.layout.shown(Pane::Sidebar) {
            out.push(UiAction::ToggleSidebar);
        }
        sidebar::focus_search(cache);
    }
    if key(cmd_shift, Key::M) {
        out.push(UiAction::OpenModels(ModelsView::Installed));
    }
    if key(cmd, Key::Comma) {
        out.push(UiAction::OpenSettings(SettingsSection::General));
    }
    if key(cmd, Key::Slash) {
        out.push(UiAction::OpenSettings(SettingsSection::Keybindings));
    }
    // Sessions in the sidebar's order: Mod+1 to Mod+9, above and below, the next waiting.
    let order = model.sidebar_order();
    let at = model
        .active
        .as_ref()
        .and_then(|a| order.iter().position(|(_, id)| id == a));
    let go = |i: usize| {
        order.get(i).map(|(project, id)| UiAction::SelectSession {
            project: project.clone(),
            id: id.clone(),
        })
    };
    let digits = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    for (i, k) in digits.into_iter().enumerate() {
        if key(cmd, k) {
            out.extend(go(i));
        }
    }
    let (prev, next) = if mac {
        (
            key(cmd_shift, Key::OpenBracket),
            key(cmd_shift, Key::CloseBracket),
        )
    } else {
        (key(cmd, Key::PageUp), key(cmd, Key::PageDown))
    };
    if prev {
        out.extend(at.and_then(|i| i.checked_sub(1)).and_then(&go));
    }
    if next {
        out.extend(go(at.map_or(0, |i| i + 1)));
    }
    if key(cmd_shift, Key::A) {
        let n = order.len();
        let start = at.map_or(0, |i| i + 1);
        let waiting = (0..n)
            .map(|k| (start + k) % n)
            .find(|&i| model.status(&order[i].1).needs_user());
        out.extend(waiting.and_then(&go));
    }
    out
}

/// Esc, when no floating surface took it: the newest toast, then a drawer, then a route
/// other than the workspace. Otherwise it is left for the session.
fn escape(ctx: &Context, model: &AppModel, search_had_focus: bool, out: &mut Vec<UiAction>) {
    if !ctx.input(|i| i.key_pressed(Key::Escape)) || search_had_focus || floating_open(ctx) {
        return;
    }
    let action = if let Some(t) = model.toasts.back() {
        UiAction::DismissToast(t.id)
    } else if model.layout.drawer.is_some() {
        UiAction::CloseDrawer
    } else if matches!(model.route, Route::Models(_) | Route::Settings(_)) {
        UiAction::LeaveRoute
    } else {
        return;
    };
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    out.push(action);
}

/// The base roles of the look as a theme, for the A1 onboarding page until the
/// onboarding package draws it from the look.
fn theme_of(look: &Look) -> Theme {
    Theme {
        name: String::new(),
        dark: look.palette.dark,
        high_contrast: look.palette.high_contrast,
        terminal_default: false,
        colors: look.palette.base.clone(),
        app: Default::default(),
    }
}

/// One frame of the window. `session` is the session on screen, if its view is open.
pub fn frame(
    ui: &mut Ui,
    model: &AppModel,
    cache: &mut UiCache,
    session: Option<OnScreen<'_>>,
) -> Vec<UiAction> {
    let mut out = Vec::new();
    let ctx = ui.ctx().clone();
    if !matches!(model.route, Route::Onboarding(_)) {
        // The palette's and the switcher's keys first: they also close them.
        palette::keys(&ctx, model, &mut out);
        switcher::keys(&ctx, model, &mut out);
        out.extend(shortcuts(&ctx, model, cache));
        // The modal layer (4.3), drawn before the workspace so it takes Esc, Enter and the
        // arrows while it is open.
        palette::palette(ui, model, cache, &mut out);
        switcher::switcher(ui, model, cache, &mut out);
    }
    toasts::show(ui, model, cache, &mut out);
    match model.route {
        Route::Onboarding(step) => {
            let theme = theme_of(&look(ui));
            pages::onboarding::show(ui, model, step, &theme, &mut out);
        }
        Route::Settings(section) => {
            banners::app(ui, model, cache, &mut out);
            settings_page(ui, model, cache, section, &mut out);
            escape(&ctx, model, false, &mut out);
        }
        Route::Workspace | Route::Models(_) => workspace(ui, model, cache, session, &mut out),
    }
    dialogs(&ctx, model, cache, &mut out);
    out
}

fn workspace(
    ui: &mut Ui,
    model: &AppModel,
    cache: &mut UiCache,
    mut session: Option<OnScreen<'_>>,
    out: &mut Vec<UiAction>,
) {
    let ctx = ui.ctx().clone();
    let look = look(ui);
    let c = look.colors();
    banners::app(ui, model, cache, out);
    let area = ui.available_rect_before_wrap();
    let width = ctx.content_rect().width();
    let shown = model.layout.panes(width);
    let (sidebar_w, inspector_w) = model.layout.docked_widths(width);
    let search_had_focus = ctx.memory(|m| m.has_focus(sidebar::search_id()));
    let mut inner = Vec::new();
    if shown.sidebar == PaneShown::Docked {
        panes::docked(ui, Pane::Sidebar, sidebar_w, out, |ui| {
            sidebar::show(ui, model, cache, &mut inner)
        });
    }
    out.append(&mut inner);
    if let Route::Models(view) = model.route {
        drawers(&ctx, model, cache, area, shown, session.as_mut(), out);
        escape(&ctx, model, search_had_focus, out);
        models_page(ui, model, cache, view, out);
        session_dialogs(&ctx, session.as_mut(), false);
        return;
    }
    // The inspector's room now; its contents after the chat area.
    let inspector = (shown.inspector == PaneShown::Docked)
        .then(|| panes::docked(ui, Pane::Inspector, inspector_w, out, |_| {}));
    egui::Panel::top("low-header")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(look.size.header)
        .frame(Frame::new().fill(c.background))
        .show(ui, |ui| {
            header::show(ui, model, cache, &mut inner);
            let r = ui.max_rect();
            ui.painter().hline(
                r.x_range(),
                r.bottom() - 0.5,
                egui::Stroke::new(look.tokens().stroke.hairline, c.border_subtle),
            );
        });
    out.append(&mut inner);
    drawers(&ctx, model, cache, area, shown, session.as_mut(), out);
    escape(&ctx, model, search_had_focus, out);
    banners::session(ui, model, cache, out);
    chat_area(
        ui,
        model,
        cache,
        session.as_mut().map(|s| &mut *s.view),
        out,
    );
    if let Some(rect) = inspector {
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(panes::region_id(Pane::Inspector))
                .max_rect(rect),
            |ui| inspector_body(ui, model, session.as_mut(), out),
        );
    }
    let pane_shown = shown.inspector != PaneShown::Closed;
    session_dialogs(&ctx, session.as_mut(), pane_shown);
}

/// What the session's inspector does while its pane is closed: it follows the session, and
/// its rewind dialog shows, every frame (ui-spec.md 6.10).
fn session_dialogs(ctx: &Context, session: Option<&mut OnScreen<'_>>, pane_shown: bool) {
    let Some(s) = session else {
        return;
    };
    if !pane_shown {
        s.inspector.follow(&s.view.state, s.actions);
    }
    inspector::rewind::show(ctx, &s.view.state, &mut s.inspector.rewind, s.actions);
}

/// The drawers of a narrow window.
fn drawers(
    ctx: &Context,
    model: &AppModel,
    cache: &mut UiCache,
    area: egui::Rect,
    shown: low_view::group::Panes,
    session: Option<&mut OnScreen<'_>>,
    out: &mut Vec<UiAction>,
) {
    let width = ctx.content_rect().width();
    let mut inner = Vec::new();
    if shown.sidebar == PaneShown::Drawer {
        let w = panes::drawer_width(Pane::Sidebar, width);
        panes::drawer(ctx, Pane::Sidebar, area, w, out, |ui| {
            sidebar::show(ui, model, cache, &mut inner)
        });
    }
    if shown.inspector == PaneShown::Drawer {
        let w = panes::drawer_width(Pane::Inspector, width);
        panes::drawer(ctx, Pane::Inspector, area, w, out, |ui| {
            inspector_body(ui, model, session, &mut inner)
        });
    }
    out.append(&mut inner);
}

/// The inspector pane's contents: the session's inspector, or, while its view is not there
/// yet (the session attaches), the tab bar alone.
fn inspector_body(
    ui: &mut Ui,
    model: &AppModel,
    session: Option<&mut OnScreen<'_>>,
    out: &mut Vec<UiAction>,
) {
    if let Some(s) = session {
        let input = InspectorInput::new(&s.view.state, inspector_tab(model.layout.inspector.tab));
        inspector::inspector(ui, &input, s.inspector, s.actions);
        return;
    }
    let t = Tokens::get();
    let facts = model
        .active
        .as_ref()
        .map(|id| model.facts(id))
        .unwrap_or_default();
    let mut changes = Tab::new("Changes").icon(Icon::Diff);
    if facts.files > 0 {
        changes = changes.badge(Badge::count(facts.files));
    }
    let mut plan = Tab::new("Plan").icon(Icon::Plan);
    if facts.todos > 0 {
        plan = plan.badge(Badge::text(format!("{}/{}", facts.todos_done, facts.todos)));
    }
    let tabs = [
        changes,
        plan,
        Tab::new("Context").icon(Icon::Context),
        Tab::new("Model").icon(Icon::Chip),
    ];
    let mut i = InspectorTab::ALL
        .iter()
        .position(|x| *x == model.layout.inspector.tab)
        .unwrap_or(0);
    let narrow = ui.max_rect().width() < t.layout.inspector_icon_tabs_below;
    let r = ui.add(
        Tabs::new(names::INSPECTOR, &mut i, tabs)
            .header_band()
            .icons_only(narrow),
    );
    if r.changed() {
        out.push(UiAction::InspectorTab(InspectorTab::ALL[i]));
    }
    let label = ["Changes", "Plan", "Context", "Model"][i.min(3)];
    Tabs::panel(ui, label, |_| {});
}

/// When it began loading, for the skeleton's 150 ms (ui-spec.md 5.16).
#[derive(Default)]
struct Loading(Option<(String, f64)>);

fn loading(ui: &mut Ui, cache: &mut UiCache, what: String) {
    let now = ui.input(|i| i.time);
    let l = cache.get::<Loading>();
    if l.0.as_ref().is_none_or(|(w, _)| *w != what) {
        l.0 = Some((what, now));
    }
    let since = l.0.as_ref().map_or(now, |(_, t)| *t);
    let t = Tokens::get();
    let pad = t.layout.column_pad;
    let w = (ui.available_width() - 2.0 * pad).min(t.layout.column);
    let x = ui.max_rect().center().x - w / 2.0;
    let r = egui::Rect::from_min_size(
        egui::pos2(x, ui.max_rect().top() + t.space.sp16),
        egui::vec2(w, 200.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
        ui.add(Skeleton::lines(3).after(since));
    });
}

/// An empty state centred in the chat area.
fn centred(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let t = Tokens::get();
    let top = ((ui.available_height() - 200.0) / 2.0).max(t.space.sp24);
    ui.add_space(top);
    add(ui);
}

fn chat_area(
    ui: &mut Ui,
    model: &AppModel,
    cache: &mut UiCache,
    session: Option<&mut SessionUi>,
    out: &mut Vec<UiAction>,
) {
    let c = look(ui).colors();
    let panel = CentralPanel::default().frame(Frame::new().fill(c.background));
    if failure::shown(model) {
        panel.show(ui, |ui| failure::show(ui, model, cache, out));
        return;
    }
    if let Some(starting) = &model.starting {
        let what = match starting {
            Starting::Folder(p) => format!("folder {}", p.display()),
            Starting::Project(p) => format!("project {p}"),
        };
        panel.show(ui, |ui| loading(ui, cache, what));
        return;
    }
    match (model.active_row(), session) {
        (Some(row), Some(view)) => {
            // Each session gets its own ids, so scroll positions and panel sizes stay
            // with it.
            ui.push_id(("session", row.id.0.as_str()), |ui| view.show(ui));
        }
        (Some(row), None) => {
            let what = format!("session {}", row.id);
            panel.show(ui, |ui| loading(ui, cache, what));
        }
        (None, _) => {
            panel.show(ui, |ui| {
                if !model.projects_loaded {
                    return;
                }
                centred(ui, |ui| {
                    let mut clicked = false;
                    if model.projects.is_empty() {
                        ui.add(
                            EmptyState::new("Open a project folder")
                                .icon(Icon::Folder)
                                .text(
                                    "LOW works inside a folder: it reads, edits and runs code \
                                     there. You can also drop a folder on this window.",
                                )
                                .primary("Add a project…", &mut clicked),
                        );
                        if clicked {
                            out.push(UiAction::AddProject);
                        }
                    } else if let Some(p) = model.current_project().and_then(|p| model.project(p)) {
                        ui.add(
                            EmptyState::new(format!("Start a session in {}", p.name))
                                .icon(Icon::Chat)
                                .primary(names::NEW_SESSION, &mut clicked),
                        );
                        if clicked {
                            out.push(UiAction::NewSession(Some(p.id.clone())));
                        }
                    }
                });
            });
        }
    }
}

/// The model manager's page: its head beside the sidebar; the page itself is the model
/// manager package's.
fn models_page(
    ui: &mut Ui,
    model: &AppModel,
    cache: &mut UiCache,
    _view: ModelsView,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    egui::Panel::top("low-models-head")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(look.size.header)
        .frame(Frame::new().fill(c.background))
        .show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().hline(
                r.x_range(),
                r.bottom() - 0.5,
                egui::Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            let inner = r.shrink2(egui::vec2(t.space.sp8, 0.0));
            let mut row = ui.new_child(
                UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            row.spacing_mut().item_spacing.x = t.space.sp8;
            let toggle = row.add(
                IconButton::new(Icon::Sidebar, names::SIDEBAR)
                    .toggled(model.layout.shown(Pane::Sidebar))
                    .shortcut(Keys::of_os(
                        KeyboardShortcut::new(Modifiers::COMMAND, Key::B),
                        row.ctx().os(),
                    )),
            );
            if toggle.clicked() {
                out.push(UiAction::ToggleSidebar);
            }
            let g = look.layout(
                row.ctx(),
                names::LOCAL_MODELS,
                theme::Type::Subheading,
                c.text_strong,
                theme::Fit::Extend,
            );
            let (rect, resp) = row.allocate_exact_size(g.size(), egui::Sense::hover());
            row.painter().galley(rect.min, g, c.text_strong);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Heading, true, names::LOCAL_MODELS)
            });
        });
    let panel = CentralPanel::default().frame(Frame::new().fill(c.background));
    if failure::shown(model) {
        panel.show(ui, |ui| failure::show(ui, model, cache, out));
    } else {
        panel.show(ui, |_| {});
    }
}

/// Settings take the whole window; their navigation and sections are the settings
/// package's. Until then: the way back.
fn settings_page(
    ui: &mut Ui,
    _model: &AppModel,
    _cache: &mut UiCache,
    _section: SettingsSection,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    egui::Panel::left("low-settings-nav")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(t.layout.settings_nav)
        .frame(Frame::new().fill(c.sidebar))
        .show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().vline(
                r.right() - 0.5,
                r.y_range(),
                egui::Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            let inner = r.shrink(t.space.sp8);
            ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                let back =
                    ui.add(NavRow::new(Icon::ChevronLeft, "Back to sessions").keycap(Key::Escape));
                if back.clicked() {
                    out.push(UiAction::LeaveRoute);
                }
            });
        });
    CentralPanel::default()
        .frame(Frame::new().fill(c.background))
        .show(ui, |_| {});
}

/// The questions asked before acting.
fn dialogs(ctx: &Context, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let Some(a) = cache.get::<Asking>().0.clone() else {
        return;
    };
    let (salt, outcome, then) = match &a {
        Ask::Archive(id) => {
            let title = format!("Archive {}?", model.title(id));
            let o = Dialog::new("low-ask-archive", title)
                .text("It is still working. It stops now and can be resumed later.")
                .action(DialogAction::cancel("Cancel"))
                .action(DialogAction::main("Archive"))
                .show(ctx, |_| ());
            ("low-ask-archive", o, UiAction::ArchiveSession(id.clone()))
        }
        Ask::RemoveProject(p) => {
            let name = model.project(p).map(|p| p.name.clone()).unwrap_or_default();
            let o = Dialog::new("low-ask-remove", format!("Remove {name} from LOW?"))
                .text("The folder and its files are not touched.")
                .action(DialogAction::cancel("Cancel"))
                .action(DialogAction::main("Remove"))
                .show(ctx, |_| ());
            ("low-ask-remove", o, UiAction::RemoveProject(p.clone()))
        }
    };
    let Some(outcome) = outcome else {
        return;
    };
    cache.get::<Asking>().0 = None;
    Dialog::reset(ctx, salt);
    if outcome == DialogOutcome::Action(1) {
        out.push(then);
    }
}
