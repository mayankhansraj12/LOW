//! The terminal view in place of the chat area (ui-spec.md 6.2): placing it, focus, global
//! keys, its context menu and drops.
//!
//! - **Placement.** [`show`] fills the chat area (below the header and the session banner)
//!   with the [`TerminalView`], the grid 8 in from each side on `background`. The sidebar,
//!   the header, the banners and the inspector are the frame's and stay as they are. An area
//!   too small for 20 x 5 cells shows the empty frame with "Make the window larger for the
//!   terminal view".
//! - **The session.** A [`TerminalSlot`] per session holds the view while the session's
//!   view mode is Terminal. It is built from a copy of the rich view's state, so it takes
//!   over mid-turn with no second attach, and the shell feeds both views every event: the
//!   rich view's state keeps the inspector and the sidebar live. The draft goes across in
//!   both directions. When the terminal program ends (`/gui`, `/tui`, `/quit`, Ctrl+D,
//!   Ctrl+C on an empty prompt) the session returns to the rich view; it is not closed.
//! - **Keys.** [`take_global_keys`] takes every key bound to a global action (G in 7.1)
//!   through the keyboard map before the grid sees it; the frame has already taken those it
//!   handles itself. Everything else reaches the terminal program while the grid has the
//!   focus, which a click anywhere in the area gives it.
//! - **Pointer.** The context menu: Copy, Paste, Select all, Switch to the rich view. Files
//!   dropped on the area are pasted as `@path` mentions, relative to the session's folder
//!   when inside it.

use super::queued::dashed_rect;
use crate::session_ui::{OpSink, SessionUi};
use crate::term::{HostAllowAll, TerminalView, TuiOptions};
use crate::ui::icons::Icon;
use crate::ui::palette::chord_of;
use crate::ui::theme::look;
use crate::ui::widgets::{Chip, EmptyState, Keys, Menu, MenuEntry, MenuItem};
use egui::{
    Align, CentralPanel, Context, Frame, Key, KeyboardShortcut, Layout, Modifiers, Rect, Stroke,
    Ui, UiBuilder,
};
use low_types::{Event, Pending, SessionId};
use low_view::app::{AppModel, UiAction, ViewMode};
use low_view::keymap::Action;
use std::path::{Path, PathBuf};

/// What the empty frame says when the area is too small for 20 x 5 cells.
pub const TOO_SMALL: &str = "Make the window larger for the terminal view";

/// What a new terminal view is built with ([`TerminalSlot::sync`]).
pub struct TerminalOpen {
    pub options: TuiOptions,
    /// Where its operations go.
    pub sink: Box<dyn OpSink>,
    /// The files whose `[keys]` and commands it reads; `None`: the defaults, none.
    pub paths: Option<low_core::config::Paths>,
    /// The host behind `/mode allow-all`'s confirmation ([`HostAllowAll`]).
    pub host: Option<low_core::host::Host>,
    /// What stages and plans `/attach`'s files: the host's store (`low_tui::StoreFiles`).
    pub files: Option<std::sync::Arc<dyn low_tui::FileHost>>,
}

/// The terminal view of one session, held while its view mode is Terminal.
#[derive(Default)]
pub struct TerminalSlot {
    view: Option<TerminalView>,
    /// The session was on screen on the last [`sync`](Self::sync).
    shown: bool,
}

impl TerminalSlot {
    pub fn view(&self) -> Option<&TerminalView> {
        self.view.as_ref()
    }

    pub fn view_mut(&mut self) -> Option<&mut TerminalView> {
        self.view.as_mut()
    }

    /// An event of the session, for the terminal program's own copy of its state.
    pub fn apply(&mut self, event: &Event) {
        if let Some(v) = &mut self.view {
            v.apply(event);
        }
    }

    /// Follow the session's view mode. Switching to Terminal (once the session is on screen)
    /// builds the view from the rich view's state and carries the composer's draft into the
    /// terminal program's prompt; switching back hands the prompt's draft to the composer,
    /// drops what the terminal program answered from the rich view's waiting cards, and
    /// drops the view. `open` gives the new view its options, where its operations go, the
    /// files whose `[keys]` and commands it reads (`None`: the defaults, none), and the host
    /// that keeps `/mode allow-all`'s confirmation for the session's project (`None`: the
    /// view's general wording, and the engine refuses an unconfirmed project).
    pub fn sync(
        &mut self,
        mode: ViewMode,
        on_screen: bool,
        rich: &mut SessionUi,
        ctx: &Context,
        open: impl FnOnce() -> TerminalOpen,
    ) {
        match (mode, &mut self.view) {
            (ViewMode::Terminal, Some(v)) => {
                if on_screen && !self.shown {
                    // Back on screen: the focus starts in the grid (ui-spec.md 7.2).
                    v.request_focus();
                }
            }
            (ViewMode::Terminal, None) if on_screen => {
                let TerminalOpen {
                    options,
                    sink,
                    paths,
                    host,
                    files,
                } = open();
                let mut v = TerminalView::from_state(rich.state.clone(), options, sink);
                let cwd = std::path::PathBuf::from(&rich.state.session.cwd);
                if let Some(paths) = paths {
                    v.configure(&paths, &cwd);
                }
                if let Some(host) = host {
                    v.set_allow_all(Box::new(HostAllowAll { host, cwd }));
                }
                if let Some(files) = files {
                    v.set_files(files);
                }
                v.set_font_size(look_term_size());
                let draft = rich.draft().to_string();
                if !draft.is_empty() {
                    v.set_draft(&draft);
                }
                v.request_focus();
                self.view = Some(v);
                ctx.request_repaint();
            }
            (ViewMode::Terminal, None) => {}
            (ViewMode::Rich, view) => {
                if let Some(v) = view.take() {
                    hand_back(&v, rich, ctx, on_screen);
                    ctx.request_repaint();
                }
            }
        }
        self.shown = on_screen;
    }
}

/// The `term` token's size: 13 points (the text size setting scales the whole window).
fn look_term_size() -> f32 {
    low_view::Tokens::get().type_scale.term.size
}

/// Give the rich view what changed in the terminal view: the draft, and the cards the
/// terminal program answered (no event takes an answered question out of `pending`).
fn hand_back(term: &TerminalView, rich: &mut SessionUi, ctx: &Context, on_screen: bool) {
    let draft = term.draft();
    if draft != rich.draft() {
        rich.set_draft(ctx, &draft);
    }
    if on_screen {
        rich.focus_composer(ctx);
    }
    let left = &term.session().state().pending;
    rich.state
        .pending
        .retain(|p| left.iter().any(|q| same_request(p, q)));
}

fn same_request(a: &Pending, b: &Pending) -> bool {
    match (a, b) {
        (Pending::Approval(a), Pending::Approval(b)) => a.id == b.id,
        (Pending::Ask(a), Pending::Ask(b)) => a.id == b.id,
        _ => false,
    }
}

/// Take this frame's presses of keys bound to the app's global actions (G in 7.1), through
/// the keyboard map, so the terminal program never sees them; what each one does goes to
/// `out`. The frame takes the global keys it handles itself before this.
pub fn take_global_keys(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    if ctx.memory(|m| m.top_modal_layer().is_some()) {
        // A dialog or the palette has the keyboard.
        return;
    }
    let platform = model.keymap.platform();
    let mut taken = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = e
            else {
                return true;
            };
            let Some(chord) = chord_of(*key, *modifiers, platform) else {
                return true;
            };
            match model.keymap.actions(chord).into_iter().find(|a| a.global()) {
                Some(action) => {
                    taken.push((action, chord));
                    false
                }
                None => true,
            }
        });
    });
    for (action, chord) in taken {
        out.extend(global_action(model, action, chord));
    }
}

/// What a global key does: the model carries out the action; Mod+1 to Mod+9 pick the
/// session in that place of the sidebar.
fn global_action(
    model: &AppModel,
    action: Action,
    chord: low_view::keymap::Chord,
) -> Option<UiAction> {
    if action != Action::GotoSession {
        return Some(UiAction::Invoke(action));
    }
    let place = model
        .keymap
        .chords(action)
        .iter()
        .position(|c| *c == chord)?;
    let (project, id) = model.sidebar_order().get(place)?.clone();
    Some(UiAction::SelectSession { project, id })
}

/// Draw the terminal view in the chat area, and what the user did there into `out`.
pub fn show(
    ui: &mut Ui,
    model: &AppModel,
    id: &SessionId,
    term: &mut TerminalView,
    out: &mut Vec<UiAction>,
) {
    let ctx = ui.ctx().clone();
    take_global_keys(&ctx, model, out);
    let c = look(ui).colors();
    CentralPanel::default()
        .frame(Frame::new().fill(c.background))
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            term.measure(&ctx);
            if !term.grid_for(area).fits() {
                too_small(ui);
                return;
            }
            // While its menu is open, or as it opens by keyboard, the keys are the menu's.
            let menu_keys = term.has_focus(&ctx)
                && ctx.input(|i| {
                    i.key_pressed(Key::Menu)
                        || (i.key_pressed(Key::F10) && i.modifiers.shift_only())
                });
            if menu_keys || Menu::is_open(&ctx, term.id()) {
                term.hold_keys();
            }
            let response = term.show(ui);
            context_menu(ui, &response, term, id, out);
            drops(ui, area, term);
        });
    for link in term.take_links() {
        out.extend(link_actions(&link, id));
    }
    if term.exit().is_some() {
        out.push(UiAction::SetView {
            id: id.clone(),
            view: ViewMode::Rich,
        });
    }
}

/// What a page the terminal program asked for opens in the app (plan-tui-settings 5.7):
/// Settings at the section the words name (or searching for them), Skills where the app
/// keeps them, the model manager, Usage on its range.
pub fn link_actions(link: &low_tui::Link, id: &SessionId) -> Vec<UiAction> {
    use crate::session_ui::{settings_actions, usage_action};
    use low_tui::Link;
    match link {
        Link::Settings(words) => settings_actions(words.as_deref().unwrap_or(""), id),
        Link::Skills => settings_actions("skills", id),
        Link::Models => vec![UiAction::OpenModels(low_view::app::ModelsView::Library)],
        Link::Usage(range) => vec![usage_action(range.as_deref().unwrap_or(""), id)],
    }
}

/// The empty frame of an area too small for 20 x 5 cells.
fn too_small(ui: &mut Ui) {
    let t = low_view::Tokens::get();
    let top = ((ui.available_height() - 120.0) / 2.0).max(t.space.sp24);
    ui.add_space(top);
    ui.add(EmptyState::new(TOO_SMALL).icon(Icon::Terminal));
}

/// Copy, Paste, Select all, Switch to the rich view (ui-spec.md 7.5).
fn context_menu(
    ui: &mut Ui,
    response: &egui::Response,
    term: &mut TerminalView,
    id: &SessionId,
    out: &mut Vec<UiAction>,
) {
    let ctx = ui.ctx().clone();
    let os = ctx.os();
    let keys = |key: Key| Keys::of_os(KeyboardShortcut::new(Modifiers::COMMAND, key), os);
    let entries = [
        MenuEntry::from(
            MenuItem::new("Copy")
                .keys(keys(Key::C))
                .enabled(term.has_selection()),
        ),
        MenuItem::new("Paste").keys(keys(Key::V)).into(),
        MenuItem::new("Select all").into(),
        MenuEntry::Separator,
        MenuItem::new("Switch to the rich view")
            .keys(Keys::from(Key::F2))
            .into(),
    ];
    match Menu::new(&entries).name("Terminal").context(ui, response) {
        Some(0) => {
            term.copy_selection(&ctx);
        }
        // The clipboard arrives as a paste on a later frame, which the grid takes.
        Some(1) => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
        Some(2) => term.select_all(),
        Some(4) => out.push(UiAction::SetView {
            id: id.clone(),
            view: ViewMode::Rich,
        }),
        _ => {}
    }
}

/// Files dragged over the area: a 2 pt dashed `accent` outline 4 inside its edge and a
/// chip saying what a drop does; dropped, they are pasted as `@path` mentions.
fn drops(ui: &mut Ui, area: Rect, term: &mut TerminalView) {
    let ctx = ui.ctx().clone();
    let over = |pos: Option<egui::Pos2>| pos.is_none_or(|p| area.contains(p));
    let (hovered, dropped) = ctx.input_mut(|i| {
        let here = over(i.pointer.latest_pos());
        let hovered = if here { i.raw.hovered_files.len() } else { 0 };
        let dropped: Vec<PathBuf> = if here {
            std::mem::take(&mut i.raw.dropped_files)
                .into_iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        } else {
            Vec::new()
        };
        (hovered, dropped)
    });
    if !dropped.is_empty() {
        let cwd = term.session().state().session.cwd.clone();
        term.paste(&mentions(&dropped, Path::new(&cwd)));
        term.request_focus();
        ctx.request_repaint();
    }
    if hovered == 0 {
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    dashed_rect(
        ui.painter(),
        area.shrink(t.space.sp4),
        t.radius.md,
        Stroke::new(2.0, look.colors().accent),
    );
    let label = match hovered {
        1 => "Drop to mention 1 file".to_string(),
        n => format!("Drop to mention {n} files"),
    };
    let chip_h = 20.0;
    let row = Rect::from_center_size(area.center(), egui::vec2(area.width(), chip_h));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(row)
            .layout(Layout::top_down(Align::Center)),
        |ui| ui.add(Chip::new(label)),
    );
}

/// `@path` mentions for dropped files, separated by spaces and followed by one: relative to
/// the session's folder when inside it, absolute otherwise (ui-spec.md 7.4).
pub fn mentions(paths: &[PathBuf], cwd: &Path) -> String {
    let mut out = String::new();
    for p in paths {
        let shown = match p.strip_prefix(cwd) {
            Ok(rel) if !rel.as_os_str().is_empty() => rel,
            _ => p.as_path(),
        };
        out.push('@');
        out.push_str(&shown.display().to_string().replace('\\', "/"));
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_become_mentions_relative_to_the_folder() {
        let cwd = Path::new("/work/api");
        let paths = [
            PathBuf::from("/work/api/src/lexer.rs"),
            PathBuf::from("/tmp/notes.txt"),
            PathBuf::from("/work/api-old/x.rs"),
            PathBuf::from("/work/api"),
        ];
        assert_eq!(
            mentions(&paths, cwd),
            "@src/lexer.rs @/tmp/notes.txt @/work/api-old/x.rs @/work/api "
        );
        assert_eq!(mentions(&[], cwd), "");
    }
}
