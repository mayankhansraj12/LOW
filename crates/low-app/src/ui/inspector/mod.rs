//! The inspector (ui-spec.md 6.1.5): what the session did and what it runs on, in four tabs,
//! Review (was Changes, D18), Plan, Context and Model, with the revert prompts (6.9) and the rewind dialog
//! (6.10); a fifth, Agents (6.1.6), in a session that has had a sub-agent or when the user
//! asks for it.
//!
//! [`inspector`] draws the pane's contents, the tab bar and the tab shown, from the
//! session's state ([`InspectorInput`]). It never changes the session: what the user did
//! comes back as [`InspectorAction`]s, operations for the engine and requests for the shell
//! (another tab, copy, open a file, a toast). What it keeps between frames that is not the
//! model's (the selected file, the reviewed marks, a diff on its way, a revert that waits for
//! the turn, the rewind dialog) is in [`InspectorUi`], one per session.
//!
//! The shell places the pane (4.5) and keeps whether it is open and its tab. The rewind
//! dialog is opened from the transcript, the composer and the palette
//! ([`InspectorUi::open_rewind`]), so it has its own entry point, [`rewind::show`], which the
//! shell calls every frame whether the pane is open or not.

pub mod agents;
pub mod changes;
pub mod context;
pub mod model;
pub mod plan;
pub mod procs;
pub mod revert;
pub mod rewind;

pub use agents::{AgentsOff, AgentsUi};
pub use changes::{ChangesUi, FileVersion};
pub use model::{MemoryView, ServerInfo, ServerMemory, ServerState, memory_view};
pub use plan::PlanUi;
pub use rewind::{RewindChoice, RewindDialog};

use crate::ui::a11y::names;
use crate::ui::icons::Icon;
use crate::ui::motion::Motion;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{Badge, EmptyState, IconButton, Keys, Tab, Tabs, tooltip};
use egui::text::TextFormat;
use egui::{
    Color32, Context, Key, KeyboardShortcut, Modifiers, Rect, Response, Role, Sense, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use low_types::{ItemId, Op, RequestId, TodoStatus};
use low_view::AppState;
use low_view::app::review::{ReviewAction, ReviewPrefs, SessionReview};
use low_view::app::{ModelsAction, UiAction};
use low_view::motion::Curve;

/// `inspector.changes` (ui-spec.md 7.1): ⇧⌘D on macOS, Ctrl+Shift+D elsewhere. A global
/// key: the shell takes it before any widget sees it, wherever the focus is.
pub const CHANGES_KEY: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::D);

/// Take [`CHANGES_KEY`] if it was pressed this frame. The shell then opens the inspector on
/// Changes, or closes it when it is there already, as the header's changes chip does (6.1.2).
pub fn take_changes_key(ctx: &Context) -> bool {
    ctx.input_mut(|i| i.consume_shortcut(&CHANGES_KEY))
}

/// The inspector's tabs: the four every session has, and Agents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InspectorTab {
    #[default]
    Review,
    Plan,
    Context,
    Model,
    /// The session's sub-agents (6.1.6): there in a session that has had one, or when the
    /// user asked for it; a window that remembers it shows Review in another session.
    Agents,
}

impl InspectorTab {
    /// The tabs every session has.
    pub const ALL: [InspectorTab; 4] = [
        InspectorTab::Review,
        InspectorTab::Plan,
        InspectorTab::Context,
        InspectorTab::Model,
    ];
    /// Every tab, for a session with sub-agents: Agents is last, so no tab moves.
    pub const WITH_AGENTS: [InspectorTab; 5] = [
        InspectorTab::Review,
        InspectorTab::Plan,
        InspectorTab::Context,
        InspectorTab::Model,
        InspectorTab::Agents,
    ];

    /// Its name, which its tab panel has too (ui-spec.md 8.3).
    pub fn name(self) -> &'static str {
        match self {
            InspectorTab::Review => names::REVIEW,
            InspectorTab::Plan => names::PLAN,
            InspectorTab::Context => names::CONTEXT,
            InspectorTab::Model => names::MODEL,
            InspectorTab::Agents => names::AGENTS,
        }
    }

    /// The icon a narrow inspector shows in place of the name (4.5).
    fn icon(self) -> Icon {
        match self {
            InspectorTab::Review => Icon::Diff,
            InspectorTab::Plan => Icon::Plan,
            InspectorTab::Context => Icon::Context,
            InspectorTab::Model => Icon::Chip,
            InspectorTab::Agents => Icon::Agents,
        }
    }

    fn index(self) -> usize {
        Self::WITH_AGENTS
            .iter()
            .position(|t| *t == self)
            .unwrap_or(0)
    }
}

/// What the inspector draws from: the session's state, and what the shell knows beside it.
pub struct InspectorInput<'a> {
    /// The session on screen.
    pub state: &'a AppState,
    /// The tab shown, as the shell keeps it.
    pub tab: InspectorTab,
    /// The model runs on this computer: reading costs are stated (6.1.5).
    pub local: bool,
    /// The local server behind the session, when the shell knows it (`Snapshot.server` and
    /// `Event::Server`, which `AppState` does not keep).
    pub server: Option<ServerInfo>,
    /// What the model overview's running server says about that server's memory (11.4
    /// D8), see [`ServerMemory`]; `None`: no bar.
    pub memory: Option<ServerMemory>,
    /// The model overview can be asked for now (it is not on its way): the Model tab asks
    /// for it each time it is shown for a local model, as its memory comes from there
    /// (12.7). After that, server events keep it fresh; nothing is read on a timer.
    pub reads_overview: bool,
    /// The server's last log lines, when the shell keeps them.
    pub server_log: Option<&'a [String]>,
    /// Where a cloud model's key comes from, as Settings words it ("Key in the keychain").
    pub key_source: Option<&'a str>,
    /// How many open sessions use the session's model, this one included: the Model tab's
    /// Stop asks first when any does.
    pub sessions: usize,
    /// What the user noted in the Review tab (`AppModel::review` of the session): kept
    /// hunks and comment drafts. `None`: nothing yet.
    pub review: Option<&'a SessionReview>,
    /// Review mode is on (`ReviewState::mode`): the tab bar's toggle shows it pressed, and
    /// the Review tab draws its own header band in the tab bar's place.
    pub review_mode: bool,
    /// The Review tab's view prefs (`ReviewState::prefs`): wrap, trim, split.
    pub prefs: ReviewPrefs,
    /// The Context tab's attached files (plan-attachments 7.12), as the session view keeps
    /// them; `None`: none.
    pub files: Option<&'a context::ContextFiles>,
    /// Now, in Unix ms: the Agents tab's times ("0:42") are read at it. The shell gives the
    /// clock it draws the sidebar's times with, so a still screen keeps its words.
    pub now_ms: u64,
}

impl<'a> InspectorInput<'a> {
    /// The input with what `AppState` has: the session's model decides whether it is local
    /// (`local/…`), and nothing more is known of its server.
    pub fn new(state: &'a AppState, tab: InspectorTab) -> Self {
        Self {
            state,
            tab,
            local: is_local(&state.model),
            server: None,
            memory: None,
            reads_overview: false,
            server_log: None,
            key_source: None,
            sessions: 0,
            review: None,
            review_mode: false,
            prefs: ReviewPrefs::default(),
            files: None,
            now_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
        }
    }
}

/// A `provider/model` of the `local` provider.
pub fn is_local(model: &str) -> bool {
    model.split_once('/').is_some_and(|(p, _)| p == "local")
}

/// What the user did in the inspector.
#[derive(Clone, Debug, PartialEq)]
pub enum InspectorAction {
    /// An operation for the session's engine: `FileDiff`, `RevertFile`, `RewindPreview`,
    /// `Rewind`, `Interrupt` or a `Command`.
    Op(Op),
    /// For the reducer, as is.
    Ui(UiAction),
    /// The user chose another tab; the shell remembers it with the window state.
    Tab(InspectorTab),
    /// Put text on the clipboard: a path, the session's id.
    Copy(String),
    /// Open a changed file with the system's own application. Relative to the session's
    /// folder, unless absolute.
    OpenFile(String),
    /// "Comment to the agent": put this reference (`@src/lexer.rs:40-49`) into the composer,
    /// move the focus there, and leave the sentence to the user (6.9).
    Mention(String),
    /// A rewind of the conversation went out: put the message back in the composer, or,
    /// when a draft is there, offer it in a toast, "Insert the old message" (6.10).
    OldMessage(String),
    /// A toast confirms what was done: "Reverted src/lexer.rs", "Rewound · restored 2 files. …".
    Toast(String),
    /// "Open the model manager".
    OpenModels,
    /// "Stop model": the local model behind the session, by its `provider/model`.
    StopModel(String),
    /// "Open the log file" of the local server.
    OpenServerLog,
    /// Scroll the transcript to this cell (a Plan row: where its step ran).
    Reveal(usize),
    /// A file of the Context tab's list (user cell `cell`'s file `file`): preview it,
    /// remove it from LOW (asks first), or put it in the tray again.
    File {
        cell: usize,
        file: usize,
        what: context::FileAct,
    },
    /// A finished sub-agent's steps are not in memory: read them from its log off the UI
    /// thread (`session.agent`'s reading, here in process), and give them to the session's
    /// [`low_view::agents::AgentTree::loaded`]. `log` is `None` when it has none.
    ReadAgent { call: String, log: Option<String> },
    /// "Review in chat": this request goes on the card, and the transcript scrolls to the
    /// sub-agent's step (`cell`, when known).
    ShowRequest {
        request: RequestId,
        cell: Option<usize>,
    },
    /// "Show in chat": the transcript scrolls to the sub-agent's step; in a narrow window
    /// the inspector's drawer closes first.
    ShowInChat(usize),
    /// "Open log": the sub-agent's log file, with the system's program for it.
    OpenLog(String),
    /// "Reveal in Finder" (the file manager's name elsewhere): the folder that holds the
    /// log.
    RevealLog(String),
}

/// What the inspector keeps between frames for one session.
#[derive(Debug, Default)]
pub struct InspectorUi {
    pub changes: ChangesUi,
    pub plan: PlanUi,
    pub agents: AgentsUi,
    pub rewind: RewindDialog,
    /// The Model tab's "Server log" is open.
    pub log_open: bool,
    /// The pass the pane was last drawn in.
    last_pass: Option<u64>,
    /// The Model tab was the one drawn then.
    model_drawn: bool,
    /// The tab drawn last, and how many times another replaced it: each change fades the
    /// new tab's content in (plan-frontier 1.7 #13).
    drawn_tab: Option<InspectorTab>,
    tab_changes: u32,
}

impl InspectorUi {
    /// Open the rewind dialog for a user message: its transcript item and its text (6.10).
    /// The transcript's `undo` button, its context menu, `/rewind` and the palette call this.
    pub fn open_rewind(&mut self, to: ItemId, message: &str) {
        self.rewind.open(to, message);
    }

    /// Follow the session: drop reviewed marks whose file changed again, and confirm
    /// reverts that are done. [`inspector`] calls it; a shell may also call it while the
    /// pane is closed, so a mark never outlives a change it did not see.
    pub fn follow(&mut self, state: &AppState, out: &mut Vec<InspectorAction>) {
        self.changes.follow(state, out);
    }

    /// The tab the window shows for this session, each frame, the pane open or not
    /// (`AppModel::inspector_shown`): the Agents tab comes to a session without sub-agents
    /// once the user asks for it (the chord, the palette, `/agents`), not because the
    /// window remembers it from another session.
    pub fn follow_tab(&mut self, pass: u64, shown: Option<low_view::app::InspectorTab>) {
        self.agents.follow_tab(pass, shown);
    }

    /// The tab drawn for `tab`: Review in place of Agents in a session that has no Agents
    /// tab (6.1.6).
    pub fn shown_tab(&self, state: &AppState, tab: InspectorTab) -> InspectorTab {
        if tab == InspectorTab::Agents && !self.agents.has_tab(state) {
            InspectorTab::Review
        } else {
            tab
        }
    }
}

/// The inspector pane's contents: the tab bar, `header` high (the band beside the header,
/// 4.1), and the tab shown below it. The pane's frame, width and place are the shell's.
pub fn inspector(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    st: &mut InspectorUi,
    out: &mut Vec<InspectorAction>,
) {
    let pass = ui.ctx().cumulative_pass_nr();
    let away = st.last_pass.is_none_or(|p| p + 1 < pass);
    if away {
        // The pane was away: nothing it had open is left floating.
        st.changes.came_back(ui.ctx());
    }
    st.last_pass = Some(pass);
    st.follow(input.state, out);
    let asked = st.shown_tab(input.state, input.tab);
    let agents_tab = st.agents.has_tab(input.state);
    // Review mode: the Review tab's own band stands where the tab bar was (6.1.5).
    let tab = if input.review_mode && asked == InspectorTab::Review {
        InspectorTab::Review
    } else {
        tab_bar(ui, input, asked, agents_tab, out)
    };
    // The Model tab comes on screen for a local model: its memory is read from the
    // overview once, then follows server events.
    let model_tab = tab == InspectorTab::Model;
    if model_tab && (away || !st.model_drawn) && input.local && input.reads_overview {
        out.push(InspectorAction::Ui(UiAction::Models(ModelsAction::Load)));
    }
    st.model_drawn = model_tab;
    // Another tab: its content fades in over `fast_ms` where the last one was (1.7 #13).
    // The old content goes at once, so no control of it is drawn twice.
    if st.drawn_tab.is_some_and(|t| t != tab) {
        st.tab_changes = st.tab_changes.wrapping_add(1);
    }
    st.drawn_tab = Some(tab);
    let fade = Motion::tween_from(
        ui.ctx(),
        ui.scope_id().with("low-tab-fade").with(st.tab_changes),
        (st.tab_changes > 0).then_some(0.0),
        1.0,
        look(ui).tokens().motion.fast_ms,
        Curve::enter(),
    );
    Tabs::panel(ui, tab.name(), |ui| {
        if fade < 1.0 {
            ui.multiply_opacity(fade);
        }
        match tab {
            InspectorTab::Review => changes::show(ui, input, &mut st.changes, out),
            InspectorTab::Plan => plan::show(ui, input, &mut st.plan, out),
            InspectorTab::Context => context::show(ui, input, out),
            InspectorTab::Model => model::show(ui, input, &mut st.log_open, out),
            InspectorTab::Agents => agents::show(ui, input, &mut st.agents, out),
        }
    });
    changes::revert_all(ui.ctx(), input.state, &mut st.changes, out);
}

/// To-dos done, and all of them.
fn plan_counts(state: &AppState) -> (usize, usize) {
    let done = state
        .todos
        .iter()
        .filter(|t| t.status == TodoStatus::Done)
        .count();
    (done, state.todos.len())
}

/// The tab bar, with the badges: the number of changed files and "3/5" of the plan, read as
/// "2 files" and "3 of 5" (8.3), and the Agents tab's live dot. Narrower than 340, or when
/// the labels do not fit, the tabs show their icons only (4.5; plan-parallel-agents 4.3).
fn tab_bar(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    shown: InspectorTab,
    agents_tab: bool,
    out: &mut Vec<InspectorAction>,
) -> InspectorTab {
    let state = input.state;
    let files = state.changes.len();
    let (done, total) = plan_counts(state);
    let narrow = ui.available_width() < look(ui).tokens().layout.inspector_icon_tabs_below;
    // A sub-agent at work, or a background command that runs.
    let live =
        state.agents.iter().any(|e| e.node.status.is_live()) || state.running_processes() > 0;
    let list: &[InspectorTab] = if agents_tab {
        &InspectorTab::WITH_AGENTS
    } else {
        &InspectorTab::ALL
    };
    let tabs = list.iter().map(|&t| {
        let tab = Tab::new(t.name()).icon(t.icon());
        match t {
            InspectorTab::Review if files > 0 => {
                tab.badge_said(Badge::count(files), files_word(files))
            }
            InspectorTab::Plan if total > 0 => tab.badge_said(
                Badge::text(format!("{done}/{total}")),
                format!("{done} of {total}"),
            ),
            InspectorTab::Agents => tab.dot(live),
            _ => tab,
        }
    });
    let mut index = shown.index().min(list.len() - 1);
    let bar = ui.add(
        Tabs::new(names::INSPECTOR, &mut index, tabs)
            .id(tabs_id())
            .header_band()
            .icons_only(narrow)
            .icons_when_cramped(),
    );
    let tab = list.get(index).copied().unwrap_or(InspectorTab::Review);
    if tab != shown {
        out.push(InspectorAction::Tab(tab));
    }
    // Review mode, at the bar's right while Review is shown: the tab takes the chat
    // area's width (6.1.5); E enters, Esc returns.
    if tab == InspectorTab::Review {
        let t = look(ui).tokens();
        let size = t.size.fixed.hit_min;
        let at = Rect::from_center_size(
            pos2(
                bar.rect.right() - t.space.sp8 - size / 2.0,
                bar.rect.center().y,
            ),
            vec2(size, size),
        );
        let mut slot = ui.new_child(UiBuilder::new().max_rect(at));
        let on = input.review_mode;
        let resp = slot.add(
            IconButton::new(Icon::Expand, names::REVIEW_MODE)
                .toggled(on)
                .shortcut(Keys::words(&["E"])),
        );
        if resp.clicked() {
            out.push(InspectorAction::Ui(UiAction::Review(ReviewAction::Mode(
                !on,
            ))));
        }
    }
    tab
}

// ---------------------------------------------------------------------------------------
// Pieces the tabs share

/// The inspector's tab bar, which F6 moves the focus to (ui-spec.md 7.2).
pub fn tabs_id() -> egui::Id {
    egui::Id::unique("low-inspector-tabs")
}

/// "1 file", "2 files".
pub fn files_word(n: usize) -> String {
    if n == 1 {
        "1 file".to_string()
    } else {
        format!("{n} files")
    }
}

/// A format of a step at another weight: `small` at weight 500, which has no step of its
/// own (ui-spec.md 3.5). Without a weight axis the step's own format is used.
pub(crate) fn weighted(ty: Type, weight: u16, color: Color32, ui: &Ui) -> TextFormat {
    let look = look(ui);
    let mut f = look.format(ty, color);
    if look.weights && !ty.token().mono {
        f.coords.clear();
        f.coords.push(b"wght", f32::from(weight));
    }
    f
}

/// Text in a format, read by assistive technology as a label. A cut line has the whole
/// text as its tooltip (ui-spec.md 5.1).
pub(crate) fn text_in(ui: &mut Ui, text: &str, format: TextFormat, fit: Fit) -> Response {
    let color = format.color;
    let g = crate::ui::theme::layout_format(ui.ctx(), text.to_string(), format, fit);
    let cut = g.elided;
    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().galley(rect.min, g, color);
    }
    let label = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    if cut {
        tooltip::show(&resp, text, None);
    }
    resp
}

/// Text in a step and colour (see [`text_in`]).
pub(crate) fn text(ui: &mut Ui, text: &str, ty: Type, color: Color32, fit: Fit) -> Response {
    let format = look(ui).format(ty, color);
    text_in(ui, text, format, fit)
}

/// A heading: a card's or a section's title.
pub(crate) fn heading(ui: &mut Ui, text: &str, ty: Type, color: Color32) -> Response {
    let resp = self::text(ui, text, ty, color, Fit::Truncate(ui.available_width()));
    let label = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &label));
    resp
}

/// A fact: its label in `small` `text_muted` at the left, its value at the right in tabular
/// figures, cut in the middle when long (a folder keeps its name). Assistive technology
/// reads one element, the label with the value.
pub(crate) fn fact(ui: &mut Ui, label: &str, value: &str) -> Response {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let h = look.line(Type::Small);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let l = look.layout(&ctx, label, Type::Small, c.text_muted, Fit::Extend);
    let room = (w - l.size().x - t.space.sp8).max(0.0);
    let shown =
        crate::ui::theme::elide_middle(value, room, |s| look.numbers_width(&ctx, s, Type::Small));
    let cut = shown != value;
    let v = look.layout_numbers(&ctx, shown, Type::Small, c.text, Fit::Extend);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.galley(rect.min, l, c.text_muted);
        p.galley(pos2(rect.right() - v.size().x, rect.top()), v, c.text);
    }
    let (label, value) = (label.to_string(), value.to_string());
    resp.widget_info(|| WidgetInfo {
        label: Some(label.clone()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::ListItem)
    });
    if cut {
        tooltip::show(&resp, &value, None);
    }
    resp
}

/// An empty state centred in what is left of the region (ui-spec.md 5.16, 6.12).
pub(crate) fn empty(ui: &mut Ui, icon: Icon, title: &str, body: &str) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    // The empty state's own measure: icon, 8, title, 4, text, at most 360 wide.
    let w = ui.available_width().min(360.0);
    let title_h = look
        .layout(
            ui.ctx(),
            title,
            Type::Subheading,
            c.text_strong,
            Fit::Wrap(w),
        )
        .size()
        .y;
    let text_h = look
        .layout(ui.ctx(), body, Type::Ui, c.text_muted, Fit::Wrap(w))
        .size()
        .y;
    let h = t.size.fixed.icon_lg + t.space.sp8 + title_h + t.space.sp4 + text_h;
    ui.add_space(((ui.available_height() - h) / 2.0).max(t.space.sp16));
    ui.add(EmptyState::new(title).icon(icon).text(body));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changes_key_is_mod_shift_d() {
        assert_eq!(
            CHANGES_KEY,
            KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::D)
        );
        assert!(is_local("local/granite-4.2-3b"));
        assert!(!is_local("anthropic/claude-opus-5-5"));
        assert!(!is_local("granite"));
        assert_eq!(
            (files_word(1), files_word(2), files_word(0)),
            ("1 file".into(), "2 files".into(), "0 files".into())
        );
    }
}
