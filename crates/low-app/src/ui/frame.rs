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
use super::banners::BannerAct;
use super::icons::Icon;
use super::inspector::{
    self, InspectorAction, InspectorInput, InspectorUi, ServerInfo, ServerMemory, ServerState,
};
use super::problems::ProblemAction;
use super::session::terminal;
use super::theme::look;
use super::widgets::{
    Badge, Dialog, DialogAction, DialogOutcome, EmptyState, Menu, Skeleton, Tab, Tabs,
};
use super::{UiCache, banners, failure, header, pages, palette, panes, sidebar, switcher, toasts};
use crate::session_ui::{SessionRequest, SessionUi};
use crate::term::TerminalView;
use crate::ui::session::pickers::ModelChoice;
use egui::os::OperatingSystem;
use egui::{CentralPanel, Context, Frame, Key, Modifiers, Popup, Ui, UiBuilder};
use low_types::{ProjectId, SessionId};
use low_view::app::{
    AppModel, InspectorTab, ModelState, ModelsState, ModelsView, Route, SettingsSection, Starting,
    UiAction, ViewMode,
};
use low_view::group::{Pane, PaneShown};
use low_view::tokens::Tokens;

/// The session on screen: its view, what its inspector keeps, and what the user did in the
/// inspector, for the shell to carry out (operations go to the session's engine). `term` is
/// its terminal view while its view mode is Terminal; `view` stays, and feeds the inspector.
pub struct OnScreen<'a> {
    pub view: &'a mut SessionUi,
    pub term: Option<&'a mut TerminalView>,
    pub inspector: &'a mut InspectorUi,
    pub actions: &'a mut Vec<InspectorAction>,
    /// The last lines of its local model's server log, for the Model tab (`None`: not
    /// read).
    pub server_log: Option<&'a [String]>,
}

/// The model's inspector tab as the inspector names it.
fn inspector_tab(t: InspectorTab) -> inspector::InspectorTab {
    match t {
        InspectorTab::Review => inspector::InspectorTab::Review,
        InspectorTab::Plan => inspector::InspectorTab::Plan,
        InspectorTab::Context => inspector::InspectorTab::Context,
        InspectorTab::Model => inspector::InspectorTab::Model,
        // In a session without the tab the inspector shows Review in its place
        // (`InspectorUi::shown_tab`).
        InspectorTab::Agents => inspector::InspectorTab::Agents,
    }
}

/// The inspector's tab as the model keeps it.
pub fn model_tab(t: inspector::InspectorTab) -> InspectorTab {
    match t {
        inspector::InspectorTab::Review => InspectorTab::Review,
        inspector::InspectorTab::Plan => InspectorTab::Plan,
        inspector::InspectorTab::Context => InspectorTab::Context,
        inspector::InspectorTab::Model => InspectorTab::Model,
        inspector::InspectorTab::Agents => InspectorTab::Agents,
    }
}

/// A question the frame asks before acting (ui-spec.md 4.3: archiving a working session,
/// removing a project).
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Archive(SessionId),
    RemoveProject(ProjectId),
    /// "Remove…" on a local model: its id and its file's size ("1.9 GB").
    RemoveModel {
        id: String,
        size: String,
    },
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
        out.push(UiAction::ShowReview);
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
        out.push(UiAction::OpenModels(ModelsView::Library));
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

/// "Show agents" (`view.agents`: ⇧⌘G, Ctrl+Shift+G, `/agents`): the Agents tab, or the
/// inspector closed when it shows it already (the Review chip's rule, 6.1.2). Asking
/// gives a session without sub-agents the tab (its empty state); where the window
/// remembered Agents and Review stands in for it, asking shows it rather than closing.
pub fn show_agents(model: &AppModel, session: Option<&mut OnScreen<'_>>) -> UiAction {
    let shown = model.inspector_shown();
    if let Some(s) = session {
        let standing_in =
            shown == Some(InspectorTab::Agents) && !s.inspector.agents.has_tab(&s.view.state);
        if shown != Some(InspectorTab::Agents) || standing_in {
            s.inspector.agents.ask();
        }
        if standing_in {
            return UiAction::ShowInspector(InspectorTab::Agents);
        }
    }
    UiAction::ShowAgents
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
    } else if model.route == Route::Usage
        && model.usage.undo.is_some()
        && model.usage.session.is_none()
    {
        // Esc after a narrowing of the Usage page (a bar, a drag, a day) undoes it rather
        // than leaving the page.
        UiAction::Usage(low_view::app::usage::UsageAction::Undo)
    } else if matches!(
        model.route,
        Route::Models(_) | Route::Settings(_) | Route::Usage
    ) {
        UiAction::LeaveRoute
    } else {
        return;
    };
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    out.push(action);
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
    let mut session = session;
    // The window's tab, followed each frame for the session on screen: the Agents tab
    // comes to a session when the user asks for it.
    if let Some(s) = session.as_mut() {
        s.inspector
            .follow_tab(ctx.cumulative_pass_nr(), model.inspector_shown());
    }
    if !matches!(model.route, Route::Onboarding(_)) {
        // The palette's and the switcher's keys first: they also close them.
        palette::keys(&ctx, model, &mut out);
        switcher::keys(&ctx, model, &mut out);
        out.extend(shortcuts(&ctx, model, cache));
        if ctx.memory(|m| m.top_modal_layer().is_none()) {
            for _ in palette::take_chords(&ctx, model, low_view::keymap::Action::ShowAgents) {
                out.push(show_agents(model, session.as_mut()));
            }
        }
        // The modal layer (4.3), drawn before the workspace so it takes Esc, Enter and the
        // arrows while it is open.
        let from = out.len();
        palette::palette(ui, model, cache, &mut out);
        // The palette's "Show agents" goes the chord's way, which knows when Review stands
        // in for a remembered Agents tab (and gives the session the tab when asked).
        let show = UiAction::Palette(low_view::app::PaletteAction::Run(
            low_view::palette::Target::Action(low_view::keymap::Action::ShowAgents),
        ));
        if let Some(i) = out[from..].iter().position(|a| *a == show) {
            out[from + i] = UiAction::Palette(low_view::app::PaletteAction::Close);
            out.insert(from + i + 1, show_agents(model, session.as_mut()));
        }
        switcher::switcher(ui, model, cache, &mut out);
    }
    toasts::show(ui, model, cache, &mut out);
    if model.route == Route::Workspace {
        pane_keys(&ctx, model, cache, session.as_mut());
    }
    match model.route {
        Route::Onboarding(_) => pages::onboarding::screen(ui, model, cache, &mut out),
        Route::Settings(_) => {
            let mut acts = Vec::new();
            banners::app(ui, model, cache, &mut acts);
            banner_acts(model, cache, None, acts, &mut out);
            pages::settings::settings_page(ui, model, cache, &mut out);
            escape(&ctx, model, false, &mut out);
        }
        Route::Workspace | Route::Models(_) | Route::Usage => {
            workspace(ui, model, cache, session, &mut out)
        }
    }
    dialogs(&ctx, model, cache, &mut out);
    super::session::allow_all::show(&ctx, model, &mut out);
    plan_welcome(&ctx, model, &mut out);
    super::trust::dialog(&ctx, model, &mut out);
    super::broad::dialog(&ctx, model, &mut out);
    out
}

/// F6 or Shift+F6 asked for from outside the frame (the palette's "Next pane").
#[derive(Default)]
struct PaneStep(Option<bool>);

/// Move the focus to the next pane (`forward`) or the previous one on the next frame, as
/// F6 and Shift+F6 do.
pub fn step_pane(cache: &mut UiCache, forward: bool) {
    cache.get::<PaneStep>().0 = Some(forward);
}

/// A place F6 stops at (ui-spec.md 4.4, 7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    SidebarList,
    SidebarGrip,
    Transcript(egui::Id),
    Composer(egui::Id),
    Terminal,
    InspectorGrip,
    InspectorTabs,
}

/// F6 and Shift+F6 (`app.pane_next`, `app.pane_prev`): the focus moves through the panes
/// that are open, in reading order, the docked panes' grips among them: the sidebar's list,
/// its grip, the transcript, the composer (or the terminal grid), the inspector's grip and
/// its tabs.
fn pane_keys(
    ctx: &Context,
    model: &AppModel,
    cache: &mut UiCache,
    session: Option<&mut OnScreen<'_>>,
) {
    use low_view::keymap::Action as A;
    if ctx.memory(|m| m.top_modal_layer().is_some()) {
        return;
    }
    let mut step = cache.get::<PaneStep>().0.take();
    // In the terminal view the grid takes the app's global keys itself (they come back as
    // `step_pane` through the shell).
    let terminal = session.as_ref().is_some_and(|s| {
        s.term.is_some() && model.view(&s.view.state.session.id) == ViewMode::Terminal
    });
    if !terminal {
        if !palette::take_chords(ctx, model, A::NextPane).is_empty() {
            step = Some(true);
        }
        if !palette::take_chords(ctx, model, A::PreviousPane).is_empty() {
            step = Some(false);
        }
    }
    let Some(forward) = step else {
        return;
    };
    let shown = model.layout.panes(ctx.content_rect().width());
    let mut stops = Vec::new();
    if shown.sidebar != PaneShown::Closed {
        stops.push(Stop::SidebarList);
    }
    if shown.sidebar == PaneShown::Docked {
        stops.push(Stop::SidebarGrip);
    }
    let mut term_focus = false;
    if let Some(s) = &session {
        let id = s.view.state.session.id.clone();
        match s.term.as_deref() {
            Some(t) if model.view(&id) == ViewMode::Terminal => {
                stops.push(Stop::Terminal);
                term_focus = t.has_focus(ctx);
            }
            _ => {
                if let Some(list) = s.view.transcript().list_id() {
                    stops.push(Stop::Transcript(list));
                }
                stops.push(Stop::Composer(super::session::composer::text_id(&id.0)));
            }
        }
    }
    if shown.inspector == PaneShown::Docked {
        stops.push(Stop::InspectorGrip);
    }
    if shown.inspector != PaneShown::Closed {
        stops.push(Stop::InspectorTabs);
    }
    if stops.is_empty() {
        return;
    }
    let focused = ctx.memory(|m| m.focused());
    let at = stops.iter().position(|s| match s {
        Stop::SidebarList => focused == Some(sidebar::list_id()),
        Stop::SidebarGrip => focused == Some(panes::grip_id(Pane::Sidebar)),
        Stop::Transcript(id) | Stop::Composer(id) => focused == Some(*id),
        Stop::Terminal => term_focus,
        Stop::InspectorGrip => focused == Some(panes::grip_id(Pane::Inspector)),
        Stop::InspectorTabs => focused == Some(inspector::tabs_id()),
    });
    let n = stops.len();
    let next = match (at, forward) {
        (Some(i), true) => (i + 1) % n,
        (Some(i), false) => (i + n - 1) % n,
        (None, true) => 0,
        (None, false) => n - 1,
    };
    let focus = |id: egui::Id| ctx.memory_mut(|m| m.request_focus(id));
    match stops[next] {
        Stop::SidebarList => focus(sidebar::list_id()),
        Stop::SidebarGrip => panes::focus_grip(ctx, Pane::Sidebar),
        Stop::Transcript(id) | Stop::Composer(id) => focus(id),
        Stop::Terminal => {
            if let Some(t) = session.and_then(|s| s.term.as_deref_mut()) {
                t.request_focus();
            }
        }
        Stop::InspectorGrip => panes::focus_grip(ctx, Pane::Inspector),
        Stop::InspectorTabs => focus(inspector::tabs_id()),
    }
    ctx.request_repaint();
}

/// "You're using your ChatGPT plan": once, after the first sign-in that allows plan use
/// (OpenAI's guidelines). "Got it", Esc or the scrim close it.
fn plan_welcome(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    use low_view::app::chatgpt;
    const SALT: &str = "low-plan-welcome";
    if !model.plan_welcome {
        return;
    }
    let outcome = Dialog::new(SALT, chatgpt::WELCOME_TITLE)
        .text(chatgpt::WELCOME_BODY)
        .action(DialogAction::main(chatgpt::WELCOME_OK))
        .show(ctx, |_| ());
    if outcome.is_some() {
        Dialog::reset(ctx, SALT);
        out.push(UiAction::DismissPlanWelcome);
    }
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
    let mut acts = Vec::new();
    banners::app(ui, model, cache, &mut acts);
    banner_acts(model, cache, session.as_mut(), acts, out);
    let area = ui.available_rect_before_wrap();
    let width = ctx.content_rect().width();
    let shown = model.layout.panes(width);
    let (sidebar_w, inspector_w) = model.layout.docked_widths(width);
    // Esc in a focused terminal grid is the terminal program's (ui-spec.md 6.2).
    let term_focus = session
        .as_ref()
        .and_then(|s| s.term.as_deref())
        .is_some_and(|t| t.has_focus(&ctx));
    let search_had_focus = ctx.memory(|m| m.has_focus(sidebar::search_id())) || term_focus;
    let mut inner = Vec::new();
    // The docked panes slide open and closed (3.8).
    let (sidebar_open, sidebar_full) = panes::slide(
        &ctx,
        Pane::Sidebar,
        shown.sidebar == PaneShown::Docked,
        sidebar_w,
    );
    if sidebar_open > 0.0 {
        panes::docked(ui, Pane::Sidebar, sidebar_full, sidebar_open, out, |ui| {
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
    if model.route == Route::Usage {
        drawers(&ctx, model, cache, area, shown, session.as_mut(), out);
        escape(&ctx, model, search_had_focus, out);
        pages::usage::usage_page(ui, model, cache, out);
        session_dialogs(&ctx, session.as_mut(), false);
        return;
    }
    // Review mode (plan-frontier 5.2): the Review tab takes the chat area's width, and the
    // inspector's own pane gives its room back. Esc, or the toggle, returns.
    let wide_review = review_takes_chat(model, session.is_some(), shown.inspector);
    let mut shown = shown;
    if wide_review {
        shown.inspector = PaneShown::Closed;
    }
    // The inspector's room now; its contents after the chat area.
    let (inspector_open, inspector_full) = panes::slide(
        &ctx,
        Pane::Inspector,
        shown.inspector == PaneShown::Docked,
        inspector_w,
    );
    let inspector = (!wide_review && inspector_open > 0.0).then(|| {
        panes::docked(
            ui,
            Pane::Inspector,
            inspector_full,
            inspector_open,
            out,
            |_| {},
        )
    });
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
    let mut acts = Vec::new();
    let state = session.as_ref().map(|s| &s.view.state);
    banners::session(ui, model, cache, state, &mut acts);
    banner_acts(model, cache, session.as_mut(), acts, out);
    if wide_review {
        CentralPanel::default()
            .frame(Frame::new().fill(panes::fill(Pane::Inspector, &c)))
            .show(ui, |ui| inspector_body(ui, model, session.as_mut(), out));
    } else {
        chat_area(ui, model, cache, session.as_mut(), out);
    }
    if let Some(pane) = inspector {
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(panes::region_id(Pane::Inspector))
                .max_rect(pane.content),
            |ui| {
                ui.set_clip_rect(pane.shown.intersect(ui.clip_rect()));
                inspector_body(ui, model, session.as_mut(), out)
            },
        );
    }
    let pane_shown = wide_review || shown.inspector != PaneShown::Closed;
    session_dialogs(&ctx, session.as_mut(), pane_shown);
}

/// Review mode is on and the inspector, shown on Review, has a session: the tab is drawn
/// in the chat area's place.
pub fn review_takes_chat(model: &AppModel, session: bool, inspector: PaneShown) -> bool {
    model.review.mode
        && session
        && inspector != PaneShown::Closed
        && model.layout.inspector.tab == InspectorTab::Review
}

/// Carry out what a banner's buttons asked for.
fn banner_acts(
    model: &AppModel,
    cache: &mut UiCache,
    mut session: Option<&mut OnScreen<'_>>,
    acts: Vec<BannerAct>,
    out: &mut Vec<UiAction>,
) {
    for a in acts {
        match a {
            BannerAct::Ui(a) => out.push(a),
            BannerAct::Problem(p) => problem_action(model, cache, session.as_deref_mut(), p, out),
        }
    }
}

/// Carry out a button of a problem's banner or error block (ui-spec.md 6.11).
pub fn problem_action(
    model: &AppModel,
    cache: &mut UiCache,
    session: Option<&mut OnScreen<'_>>,
    a: ProblemAction,
    out: &mut Vec<UiAction>,
) {
    use low_view::app::{ModelsAction, OnboardingAction, PaletteAction};
    use low_view::palette::Step;
    match a {
        ProblemAction::RunModel(id) => out.push(UiAction::Models(ModelsAction::Run(id))),
        ProblemAction::OpenModels => out.push(UiAction::OpenModels(ModelsView::Library)),
        ProblemAction::OpenCatalog => out.push(UiAction::OpenModels(ModelsView::Discover)),
        ProblemAction::ChooseModel => {
            out.push(UiAction::Palette(PaletteAction::Open(Some(Step::Model))))
        }
        ProblemAction::ContinueTurn => {
            if let Some(s) = session {
                s.view.send_user_text("continue");
            }
        }
        ProblemAction::OpenProviders => {
            out.push(UiAction::OpenSettings(SettingsSection::Providers))
        }
        ProblemAction::HowToInstall => out.push(UiAction::Copy {
            text: low_core::setup::install_command().to_string(),
            said: "Copied the install command".into(),
        }),
        ProblemAction::LocateServer => {
            out.push(UiAction::Onboarding(OnboardingAction::LocateServer))
        }
        ProblemAction::Compact => {
            if let Some(s) = session {
                s.actions.push(InspectorAction::Op(low_types::Op::Command {
                    command: low_types::Command::Compact,
                }));
            }
        }
        ProblemAction::RemoveProject => {
            if let Some(row) = model.active_row() {
                ask(cache, Ask::RemoveProject(row.project.clone()));
            }
        }
        ProblemAction::LocateProject => {
            if let Some(row) = model.active_row() {
                out.push(UiAction::LocateProject(row.project.clone()));
            }
        }
        ProblemAction::ChangeModel { model, change } => {
            out.push(UiAction::ChangeLocalModel { model, change })
        }
        ProblemAction::OpenConfig => {
            if let Some(p) = &model.config_problem {
                let path = super::problems::config_path(p);
                out.push(UiAction::OpenUrl(format!("file://{}", path.display())));
            }
        }
        ProblemAction::ReloadConfig => out.push(UiAction::ReloadConfig),
    }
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

/// The local server behind a session, as the models to choose and the session's own
/// events tell it.
fn server_info(model: &AppModel, state: &low_view::AppState) -> Option<ServerInfo> {
    use low_types::LocalState;
    let m = &model.models;
    let loading = ServerInfo {
        state: ServerState::Loading,
        port: 0,
        ctx: 0,
    };
    let Some(row) = m.row(&state.model) else {
        return state.loading.as_ref().map(|_| loading);
    };
    let (port, ctx) = match row.state {
        Some(LocalState::Ready { port, ctx, .. }) => (port, ctx),
        _ => (0, 0),
    };
    let st = match m.row_state(row) {
        ModelState::Running => ServerState::Ready,
        ModelState::Loading => ServerState::Loading,
        ModelState::Failed(_) => ServerState::Failed,
        ModelState::Stopped if state.loading.is_some() => ServerState::Loading,
        ModelState::Stopped => ServerState::Stopped,
    };
    Some(ServerInfo {
        state: st,
        port,
        ctx,
    })
}

/// The memory of the local server behind a session, from the model overview's running
/// server (11.4 D8, 12.7): the plan's parts, its KV cache type and how many other sessions
/// wait for the model. `None` without a running server or its plan: no bar.
fn server_memory(model: &AppModel, state: &low_view::AppState) -> Option<ServerMemory> {
    let m = &model.models;
    let plan = m.running_server(&state.model)?.memory.as_ref()?;
    Some(ServerMemory {
        used_mib: plan.used_mib(),
        budget_mib: plan.budget_mib,
        parts: Some(pages::models::parts(plan)),
        kv: Some(plan.kv.clone()).filter(|k| !k.is_empty()),
        waiting: Some(m.others_waiting_for(&state.model, &state.session.id)),
    })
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
        let mut input =
            InspectorInput::new(&s.view.state, inspector_tab(model.layout.inspector.tab));
        // The clock the sidebar's times are read at: a still screen keeps its words.
        if model.clock.unix > 0 {
            input.now_ms = model.clock.unix as u64 * 1000;
        }
        // What the user noted in Review (kept hunks, comment drafts) and review mode.
        input.review = model.review.of(&s.view.state.session.id);
        input.review_mode = model.review.mode;
        // The saved view prefs (wrap, trim, split), so the tab opens as it was left.
        input.prefs = model.review.prefs;
        input.files = s.view.context_files();
        if input.local {
            input.server = server_info(model, &s.view.state);
            input.sessions = ModelsState::sessions_using(model, &s.view.state.model).len();
            input.server_log = s.server_log;
            input.memory = server_memory(model, &s.view.state);
            input.reads_overview = !model.models.loading;
        }
        inspector::inspector(ui, &input, s.inspector, s.actions);
        return;
    }
    let t = Tokens::get();
    let facts = model
        .active
        .as_ref()
        .map(|id| model.facts(id))
        .unwrap_or_default();
    let mut changes = Tab::new("Review").icon(Icon::Diff);
    if facts.files > 0 {
        let said = inspector::files_word(facts.files);
        changes = changes.badge_said(Badge::count(facts.files), said);
    }
    let mut plan = Tab::new("Plan").icon(Icon::Plan);
    if facts.todos > 0 {
        let (done, all) = (facts.todos_done, facts.todos);
        plan = plan.badge_said(
            Badge::text(format!("{done}/{all}")),
            format!("{done} of {all}"),
        );
    }
    let mut tabs = vec![
        changes,
        plan,
        Tab::new("Context").icon(Icon::Context),
        Tab::new("Model").icon(Icon::Chip),
    ];
    let list: &[InspectorTab] = if facts.has_agents {
        tabs.push(
            Tab::new(names::AGENTS)
                .icon(Icon::Agents)
                .dot(facts.agents.live() > 0),
        );
        &InspectorTab::WITH_AGENTS
    } else {
        &InspectorTab::ALL
    };
    let mut i = list
        .iter()
        .position(|x| *x == model.layout.inspector.tab)
        .unwrap_or(0);
    let narrow = ui.max_rect().width() < t.layout.inspector_icon_tabs_below;
    let r = ui.add(
        Tabs::new(names::INSPECTOR, &mut i, tabs)
            .id(inspector::tabs_id())
            .header_band()
            .icons_only(narrow)
            .icons_when_cramped(),
    );
    if r.changed() {
        out.push(UiAction::InspectorTab(list[i]));
    }
    let label = ["Review", "Plan", "Context", "Model", names::AGENTS][i.min(4)];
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

/// The chat area: the session's rich view, or its terminal view in place of it (6.2).
fn chat_area(
    ui: &mut Ui,
    model: &AppModel,
    cache: &mut UiCache,
    session: Option<&mut OnScreen<'_>>,
    out: &mut Vec<UiAction>,
) {
    let c = look(ui).colors();
    let panel = CentralPanel::default().frame(Frame::new().fill(c.background));
    if failure::shown(model) {
        panel.show(ui, |ui| failure::show(ui, model, cache, out));
        return;
    }
    if model.waits_for_download() {
        first_message(ui, model, out);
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
    // Selected, and open in another program (6.11): "Try again" opens it once it is free.
    if let (Some((title, text)), Some(id)) = (model.open_elsewhere(), model.active.clone()) {
        panel.show(ui, |ui| {
            centred(ui, |ui| {
                let mut again = false;
                ui.add(
                    EmptyState::new(title)
                        .icon(Icon::Info)
                        .text(text)
                        .primary("Try again", &mut again),
                );
                if again && let Some(project) = model.project_of(&id).cloned() {
                    out.push(UiAction::SelectSession { project, id });
                }
            });
        });
        return;
    }
    match (model.active_row(), session) {
        (Some(row), Some(s)) => {
            // Each session gets its own ids, so scroll positions and panel sizes stay
            // with it.
            let id = row.id.clone();
            ui.push_id(("session", id.0.as_str()), |ui| {
                match s.term.as_deref_mut() {
                    Some(term) if model.view(&id) == ViewMode::Terminal => {
                        terminal::show(ui, model, &id, term, out)
                    }
                    _ => {
                        // The model picker offers the models to choose, as they are now:
                        // the recent ones first, then the rest under their headings.
                        let recents = ModelsState::recent_models(model);
                        let choices = model
                            .models
                            .picker(&recents, "")
                            .into_iter()
                            .flat_map(|(group, rows)| {
                                rows.into_iter()
                                    .map(|p| {
                                        ModelChoice::of_picker(
                                            &group,
                                            p.row,
                                            p.note,
                                            p.hint.as_deref(),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .collect();
                        s.view.set_models(choices);
                        // A link named a block of this session: scroll to it, once.
                        if let Some((at, handle)) = &model.reveal
                            && *at == id
                        {
                            s.view.reveal_handle(handle);
                            out.push(UiAction::Revealed);
                        }
                        // Queued for its local model, or what its cache costs.
                        let queue = low_view::app::queue_note(model, &id);
                        let note = low_view::app::cache_note(model, &id, &s.view.state.meter);
                        s.view.set_queue(queue, note);
                        // The clock the Agents tab reads: the transcript's sub-agent times
                        // count on it too.
                        if model.clock.unix > 0 {
                            s.view.set_clock_ms(model.clock.unix as u64 * 1000);
                        }
                        s.view.show(ui);
                        for r in s.view.take_requests() {
                            match r {
                                SessionRequest::ManageModels => {
                                    out.push(UiAction::OpenModels(ModelsView::Library))
                                }
                                // One rewind dialog per session: its inspector's.
                                SessionRequest::Rewind { to, text } => {
                                    s.inspector.open_rewind(to, &text)
                                }
                                SessionRequest::Ui(UiAction::ShowAgents) => {
                                    out.push(show_agents(model, Some(&mut *s)))
                                }
                                SessionRequest::Ui(a) => out.push(a),
                                SessionRequest::Toast(text) => {
                                    s.actions.push(InspectorAction::Toast(text))
                                }
                                SessionRequest::Problem(a) => {
                                    problem_action(model, cache, Some(&mut *s), a, out)
                                }
                                SessionRequest::Fork { item } => out.push(UiAction::ForkSession {
                                    id: id.clone(),
                                    at: item,
                                }),
                            }
                        }
                        // "Show in Agents" (a row's menu, a report's foot, the approval
                        // card's from-line): the tab comes with the sub-agent selected.
                        if let Some(call) = s.view.take_agent_shown() {
                            s.inspector.agents.ask();
                            s.inspector
                                .agents
                                .select(&s.view.state.agents, &format!("agent/{call}"));
                        }
                        // A start card's "Show output": the Agents tab opens at once, with
                        // the command selected and its output shown.
                        let procs = &s.view.state.processes;
                        let mine = |c: &str| procs.iter().any(|p| p.call == c);
                        let asked = crate::ui::session::tool::take_asks(
                            ui.ctx(),
                            crate::ui::session::tool::OUTPUT_ASKS,
                            mine,
                        );
                        let ids: Vec<String> = asked
                            .iter()
                            .filter_map(|call| procs.iter().rfind(|p| p.call == *call))
                            .map(|p| p.id.clone())
                            .collect();
                        for id in &ids {
                            s.inspector.agents.show_process(id);
                        }
                        if !ids.is_empty() {
                            out.push(UiAction::ShowInspector(InspectorTab::Agents));
                        }
                    }
                }
            });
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
                                     there.",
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

/// An operation that goes nowhere: the composer of a session not open yet.
struct NoSession;

impl crate::session_ui::OpSink for NoSession {
    fn send(&self, _: low_types::Op) {}
}

/// While the model the first session needs downloads, the chat area has a composer of
/// its own: what is typed and sent there is the session's first message, sent once it
/// opens (ui-spec.md 6.3; the session banner says so). Until then the message stays in
/// the composer, which takes no more.
fn first_message(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    use super::session::composer::{self, ComposerProps, DockAction};
    let c = look(ui).colors();
    let folder = match &model.starting {
        Some(Starting::Folder(p)) => p.display().to_string(),
        Some(Starting::Project(p)) => model
            .project(p)
            .map(|p| p.path.display().to_string())
            .unwrap_or_default(),
        None => String::new(),
    };
    let name = model
        .onboarding
        .local
        .download
        .as_ref()
        .map(|d| d.model.clone())
        .unwrap_or_default();
    let snapshot = low_types::Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: low_types::SessionInfo {
            id: SessionId("first".into()),
            cwd: folder,
            title: None,
            created: String::new(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: Default::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: low_types::PermissionMode::Ask,
        model: low_types::ModelRef::new("local", &name),
        reasoning: None,
        reasoning_control: None,
        stats: Default::default(),
        server: None,
        busy: false,
        problem: None,
        place: Some(low_types::ModelPlace::Local),
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    };
    let state = low_view::AppState::new(&snapshot, false);
    let key = egui::Id::unique("low-first-message");
    let mut draft: String = ui.ctx().data(|d| d.get_temp(key)).unwrap_or_default();
    let sent = model.first_message.clone();
    if let Some(text) = &sent {
        draft = text.clone();
    }
    let mut props = ComposerProps::new(&state);
    props.chat_height = ui.ctx().content_rect().height();
    if sent.is_some() {
        props.disabled = Some(FIRST_MESSAGE_WAITS);
    }
    let mut acts = Vec::new();
    egui::Panel::bottom("first-dock")
        .frame(Frame::NONE.fill(c.background))
        .show_separator_line(false)
        .show(ui, |ui| {
            composer::dock(ui, &mut draft, &props, &NoSession, &mut acts)
        });
    CentralPanel::default()
        .frame(Frame::new().fill(c.background))
        .show(ui, |_| ());
    for a in acts {
        if let DockAction::Submit(text) = a {
            out.push(UiAction::FirstMessage(text.clone()));
            draft = text;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, draft));
}

/// Why the composer takes no more while the first session waits: the session banner's
/// own words.
const FIRST_MESSAGE_WAITS: &str = "Your first message is sent when it is ready.";

/// The model manager's page (the model manager package's), beside the sidebar; the
/// failure state takes the page's place while the engine keeps stopping.
fn models_page(
    ui: &mut Ui,
    model: &AppModel,
    cache: &mut UiCache,
    _view: ModelsView,
    out: &mut Vec<UiAction>,
) {
    if failure::shown(model) {
        let c = look(ui).colors();
        CentralPanel::default()
            .frame(Frame::new().fill(c.background))
            .show(ui, |ui| failure::show(ui, model, cache, out));
    } else {
        pages::models::models_page(ui, model, cache, out);
    }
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
        // ui-spec.md 6.5: the file goes, with a solid danger button.
        Ask::RemoveModel { id, size } => {
            let o = Dialog::new("low-ask-remove-model", format!("Remove {id}?"))
                .text(format!("The {size} file is deleted from this computer."))
                .destructive()
                .action(DialogAction::cancel("Cancel"))
                .action(DialogAction::main("Remove"))
                .show(ctx, |_| ());
            (
                "low-ask-remove-model",
                o,
                UiAction::Models(low_view::app::ModelsAction::RemoveModel(id.clone())),
            )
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
