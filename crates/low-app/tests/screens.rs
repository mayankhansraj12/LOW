//! The design review's captures of the egui app (the design pass, D14), as
//! `research/screens/` was first made: the mockup screens of `low_view::fixtures`, drawn
//! by `egui_kittest`'s wgpu renderer at 2x and written as PNG. Ignored, since it needs a
//! GPU and writes files:
//!
//! ```text
//! LOW_SCREENS_DIR=/tmp/screens cargo test -p low-app --no-default-features \
//!     --test screens -- --ignored
//! ```
//!
//! Each screen goes to `$LOW_SCREENS_DIR/full/egui-<name>.png` at full size and to
//! `$LOW_SCREENS_DIR/egui-<name>.png` scaled to 900 px on its long side, the Mac set's
//! (`LowApp --screens DIR`) names and sizes. Without `LOW_SCREENS_DIR` they go to
//! `target/screens`.

use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::TerminalView;
use low_app::term::TuiOptions;
use low_app::ui::UiCache;
use low_app::ui::frame::OnScreen;
use low_app::ui::inspector::{InspectorAction, InspectorUi};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{ContextMeter, ModelRef, Op, PermissionMode, Snapshot};
use low_view::AppState;
use low_view::app::review::ReviewAction;
use low_view::app::{
    AppAction, AppModel, InspectorTab, ModelsAction, ModelsView, UiAction, ViewMode,
};
use low_view::fixtures::{self, Screen};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Draw in the built-in light theme instead of the dark one (the `light-` captures).
static LIGHT: AtomicBool = AtomicBool::new(false);

fn theme() -> low_view::theme::Theme {
    if LIGHT.load(Ordering::Relaxed) {
        low_view::theme::low_light()
    } else {
        low_view::theme::low_dark()
    }
}

/// The longest side of the scaled copies, in pixels.
const SCALED_SIDE: u32 = 900;

struct Discard;

impl OpSink for Discard {
    fn send(&self, _op: Op) {}
}

/// A screen as the shell draws it (as `tests/outline.rs` builds it).
struct App {
    model: AppModel,
    cache: UiCache,
    session: Option<(SessionUi, InspectorUi, Option<TerminalView>)>,
    actions: Vec<InspectorAction>,
}

fn snapshot(state: &AppState) -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: state.session.clone(),
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("local", "granite-4.2-3b"),
        reasoning: None,
        reasoning_control: None,
        stats: Default::default(),
        server: None,
        busy: false,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("low-app-screens-{}", std::process::id()))
}

fn session_ui(state: AppState) -> SessionUi {
    let dir = scratch();
    let mut ui = SessionUi::new(
        &snapshot(&state),
        Box::new(Discard),
        GuiOptions {
            theme: theme(),
            themes_dir: dir.join("themes"),
            prefs: Default::default(),
            prefs_file: dir.join("ui.toml"),
            auto_allowed: false,
        },
    );
    ui.set_embedded(true);
    ui.state = state;
    ui
}

fn terminal_view(state: AppState) -> TerminalView {
    let dir = scratch();
    TerminalView::from_state(
        state,
        TuiOptions {
            theme: theme(),
            themes_dir: dir.join("themes"),
            prefs: Default::default(),
            prefs_file: dir.join("ui.toml"),
            auto_allowed: false,
            gui_available: true,
            intro: false,
        },
        Box::new(Discard),
    )
}

/// A screen in a harness that renders with wgpu at 2x, after `set` changed its model.
fn harness(screen: Screen, set: impl FnOnce(&mut AppModel)) -> Harness<'static, App> {
    harness_with(screen, set, |_| {})
}

/// [`harness_with`], after `view` changed the session's view (its tray).
fn harness_with(
    screen: Screen,
    set: impl FnOnce(&mut AppModel),
    session: impl FnOnce(&mut AppState),
) -> Harness<'static, App> {
    harness_view(screen, set, session, |_| {})
}

/// [`harness`], after `session` changed the session on screen and `view` its view.
fn harness_view(
    screen: Screen,
    set: impl FnOnce(&mut AppModel),
    session: impl FnOnce(&mut AppState),
    view: impl FnOnce(&mut SessionUi),
) -> Harness<'static, App> {
    let mut st = fixtures::screen(screen);
    set(&mut st.model);
    if let Some(s) = st.session.as_mut() {
        session(s);
    }
    let terminal = st
        .model
        .active
        .as_ref()
        .is_some_and(|id| st.model.view(id) == ViewMode::Terminal);
    let app = App {
        model: st.model,
        cache: UiCache::default(),
        session: st.session.map(|s| {
            let term = terminal.then(|| terminal_view(s.clone()));
            let mut ui = session_ui(s);
            view(&mut ui);
            (ui, InspectorUi::default(), term)
        }),
        actions: Vec::new(),
    };
    let (w, h) = screen.size();
    let mut h = Harness::builder()
        .with_size(vec2(w, h))
        .with_pixels_per_point(2.0)
        .with_max_steps(40)
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let App {
                    model,
                    cache,
                    session,
                    actions,
                } = app;
                let on = session.as_mut().map(|(view, inspector, term)| OnScreen {
                    view,
                    term: term.as_mut(),
                    inspector,
                    actions,
                    server_log: None,
                });
                let _ = low_app::ui::frame(ui, model, cache, on);
                low_app::ui::end_frame(ui.ctx());
            },
            app,
        );
    low_app::ui::theme::apply(&h.ctx, low_app::ui::theme::Look::new(&theme()));
    // Long enough for the diff's skeleton to give way and transitions to end.
    for _ in 0..30 {
        h.step();
    }
    h.run_ok();
    h
}

fn out_dir() -> PathBuf {
    std::env::var_os("LOW_SCREENS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screens"))
}

/// Draw the harness and write `egui-<name>.png`, full size and scaled.
fn write(h: &mut Harness<'static, App>, name: &str) {
    let dir = out_dir();
    std::fs::create_dir_all(dir.join("full")).unwrap();
    let image = h.render().unwrap_or_else(|e| panic!("{name}: {e}"));
    let file = format!("egui-{name}.png");
    image.save(dir.join("full").join(&file)).unwrap();
    let (w, h) = image.dimensions();
    let k = (SCALED_SIDE as f32 / w.max(h) as f32).min(1.0);
    let scaled = image::imageops::resize(
        &image,
        (w as f32 * k).round() as u32,
        (h as f32 * k).round() as u32,
        image::imageops::FilterType::Lanczos3,
    );
    scaled.save(dir.join(&file)).unwrap();
    println!("wrote {}", dir.join(&file).display());
}

#[test]
#[ignore = "draws the design review's captures: needs a GPU, writes PNGs (see the header)"]
fn the_screens_are_drawn_to_png() {
    for screen in Screen::ALL {
        let mut h = harness(screen, |_| {});
        write(&mut h, screen.name());
    }
    // The workspace with the inspector on Plan, and in review mode.
    let mut h = harness(Screen::Workspace, |m| {
        let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::InspectorTab(InspectorTab::Plan)));
    });
    write(&mut h, "workspace-plan");
    let mut h = harness(Screen::Workspace, |m| {
        let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::Review(ReviewAction::Mode(true))));
    });
    write(&mut h, "workspace-review-mode");
    // The finish round's screens (plan-finish FS-8): the model manager's three views and
    // a model's detail panel, the new-session state (ready to type in), and the composer
    // with its queued row. The providers page is `settings-providers` above.
    for (name, view) in [
        ("models-library", ModelsView::Library),
        ("models-discover", ModelsView::Discover),
        ("models-activity", ModelsView::Activity),
    ] {
        let mut h = harness(Screen::Models, |m| {
            let _ =
                low_view::app::reduce(m, AppAction::Ui(UiAction::Models(ModelsAction::Tab(view))));
        });
        write(&mut h, name);
    }
    let mut h = harness(Screen::Models, |m| {
        let _ = low_view::app::reduce(
            m,
            AppAction::Ui(UiAction::Models(ModelsAction::Tab(ModelsView::Library))),
        );
    });
    low_app::ui::pages::models::open_details(&mut h.state_mut().cache, fixtures::LOCAL);
    for _ in 0..30 {
        h.step();
    }
    h.run_ok();
    write(&mut h, "models-detail");
    // An opened empty session: the new-session state, with nothing to choose.
    let mut h = harness_with(
        Screen::Workspace,
        |m| {
            if let Some(id) = m.active.clone() {
                m.facts.remove(&id);
            }
        },
        |s| *s = AppState::new(&snapshot(s), false),
    );
    write(&mut h, "new-session");
    let mut h = harness(Screen::Workspace, |m| {
        let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::ToggleInspector));
    });
    write(&mut h, "composer-queued");
    // The light theme, as the Mac set's `mac-light-` captures.
    LIGHT.store(true, Ordering::Relaxed);
    for screen in [Screen::Workspace, Screen::Models, Screen::SettingsProviders] {
        let mut h = harness(screen, |_| {});
        write(&mut h, &format!("light-{}", screen.name()));
    }
    LIGHT.store(false, Ordering::Relaxed);
}

/// The search step (`low_view::fixtures::search_session` on the workspace screen), its step
/// and first search opened: `egui-search-step.png` and `egui-light-search-step.png`.
#[test]
#[ignore = "draws a capture: needs a GPU, writes PNGs (see the header)"]
fn the_search_step_is_drawn_to_png() {
    for (light, name) in [(false, "search-step"), (true, "light-search-step")] {
        LIGHT.store(light, Ordering::Relaxed);
        let mut h = harness_with(
            Screen::Workspace,
            |_| {},
            |s| *s = fixtures::search_session(),
        );
        h.get_by_label("Searched the web 2 times").click();
        h.run_ok();
        h.get_by_label("Web search: rust 2027 edition release")
            .click();
        // Long enough for the messages to finish rising in.
        for _ in 0..240 {
            h.step();
        }
        h.run_ok();
        write(&mut h, name);
    }
    LIGHT.store(false, Ordering::Relaxed);
}

/// The question before a chat works in the home folder (docs/trust.md), over the
/// workspace, and a new session in a scratch folder saying where it works:
/// `egui-broad-dialog.png` and `egui-new-session-scratch.png`.
#[test]
#[ignore = "draws a capture: needs a GPU, writes PNGs (see the header)"]
fn the_broad_folder_question_is_drawn_to_png() {
    let home = low_types::ProjectId("1f0c6a7d9e22".into());
    let mut h = harness(Screen::Workspace, |m| {
        let mut projects = m.projects.clone();
        projects.push(low_types::Project {
            scratch: false,
            broad: Some(low_types::Broad::Home),
            id: home.clone(),
            path: "/Users/demo".into(),
            name: "demo".into(),
            last_opened: 0,
            pinned: false,
            trusted: true,
            trust_pending: false,
            missing: false,
        });
        let _ = low_view::app::reduce(
            m,
            AppAction::Done(low_view::app::Outcome::Projects(projects)),
        );
        let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::NewSession(Some(home))));
        assert!(m.broad.asking.is_some());
    });
    write(&mut h, "broad-dialog");
    let mut h = harness_view(
        Screen::Workspace,
        |m| {
            if let Some(id) = m.active.clone() {
                m.facts.remove(&id);
            }
        },
        |s| {
            let mut snap = snapshot(s);
            snap.session.cwd = "/Users/demo/.local/share/low/scratch/20261201-1015".into();
            *s = AppState::new(&snap, false);
        },
        |v| v.set_scratch(true),
    );
    write(&mut h, "new-session-scratch");
}

/// A picture for a capture's thumbnail: a soft gradient, as the mockup's placeholders.
fn picture(dir: &Path, name: &str, w: u32, h: u32, tint: [u8; 3]) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        let t = x as f32 / w as f32;
        let u = y as f32 / h as f32;
        let mix = |c: u8, k: f32| (f32::from(c) * (0.7 + 0.3 * k)) as u8;
        image::Rgba([mix(tint[0], t), mix(tint[1], u), mix(tint[2], 1.0 - t), 255])
    });
    img.save(&path).unwrap();
    path.display().to_string()
}

/// The tray of the mockup's first state: a picture, a PDF and notes, all ready, planned
/// for the attach screen's Claude model.
fn ready_tray() -> Vec<(low_types::StagedFile, low_types::FilePlan)> {
    use low_types::{BlobId, FileBlock, FileFacts, FileForm, FileKind, StagedFile};
    let dir = scratch().join("thumbs");
    let thumb = picture(&dir, "shot.png", 512, 288, [59, 74, 107]);
    let files = [
        (
            "a1",
            "screenshot.png",
            "image/png",
            FileKind::Image,
            412_300,
            FileFacts {
                width: Some(1456),
                height: Some(819),
                ..Default::default()
            },
            Some(thumb),
        ),
        (
            "c3",
            "report.pdf",
            "application/pdf",
            FileKind::Pdf,
            1_843_200,
            FileFacts {
                pages: Some(12),
                text_layer: Some(true),
                text_bytes: Some(31_880),
                ..Default::default()
            },
            None,
        ),
        (
            "f6",
            "notes.md",
            "text/markdown",
            FileKind::Text,
            9_400,
            FileFacts {
                lines: Some(212),
                text_bytes: Some(9_400),
                ..Default::default()
            },
            None,
        ),
    ];
    let limits = fixtures::attach_inputs();
    let room = low_types::Room {
        model: "claude-opus-5-5".into(),
        free_tokens: 900_000,
        bytes_per_token: 4.0,
        read_tps: None,
        input_usd_per_mtok: Some(5.0),
        files_bytes: 0,
        files_room: None,
    };
    files
        .into_iter()
        .enumerate()
        .map(|(i, (id, name, media, kind, bytes, facts, thumb))| {
            let staged = StagedFile {
                blob: BlobId(id.repeat(32)),
                name: name.into(),
                media_type: media.into(),
                kind,
                bytes,
                facts: facts.clone(),
                thumb,
            };
            let block = FileBlock {
                blob: staged.blob.clone(),
                name: name.into(),
                media_type: media.into(),
                kind,
                bytes,
                facts,
                n: i as u32 + 1,
                form: FileForm::Auto,
                part: None,
                edge: None,
            };
            (staged, low_attach::plan(&block, &limits, &room))
        })
        .collect()
}

/// The store behind the attach captures: the fixtures' files, a picture for each image,
/// and some text for the rest.
struct ScreenFiles {
    dir: PathBuf,
}

impl low_tui::FileHost for ScreenFiles {
    fn stage(&self, _: PathBuf, _: Box<dyn Fn(low_tui::Staging) + Send + Sync>) {}
    fn plan(
        &self,
        file: &low_types::FileBlock,
        limits: &low_types::InputLimits,
        room: &low_types::Room,
    ) -> low_types::FilePlan {
        low_attach::plan(file, limits, room)
    }
    fn total(&self, plans: &[low_types::FilePlan], room: &low_types::Room) -> low_types::FileTotal {
        low_attach::total(plans, room)
    }
    fn sniff(&self, _: &Path) -> Option<low_types::FileKind> {
        None
    }
}

impl low_app::ui::session::files::AttachHost for ScreenFiles {
    fn staged(&self, blob: &low_types::BlobId) -> Option<low_types::StagedFile> {
        fixtures::attach_files()
            .into_iter()
            .find(|f| &f.blob == blob)
            .map(|f| low_types::StagedFile {
                blob: f.blob,
                name: f.name,
                media_type: f.media_type,
                kind: f.kind,
                bytes: f.bytes,
                facts: f.facts,
                thumb: None,
            })
    }
    fn thumb(&self, blob: &low_types::BlobId) -> Option<PathBuf> {
        let tint = if blob.0.starts_with("a1") {
            [59, 74, 107]
        } else {
            [90, 74, 110]
        };
        let name = format!("{}.png", &blob.0[..4]);
        Some(PathBuf::from(picture(&self.dir, &name, 512, 320, tint)))
    }
    fn preview_path(&self, blob: &low_types::BlobId, _: &str) -> Result<PathBuf, String> {
        let name = format!("big-{}.png", &blob.0[..4]);
        Ok(PathBuf::from(picture(
            &self.dir,
            &name,
            1456,
            819,
            [59, 74, 107],
        )))
    }
    fn text(
        &self,
        _: &low_types::BlobId,
        _: Option<&low_types::FilePart>,
    ) -> Result<low_core::attach::TextPart, String> {
        let text = "Quarterly report\n\nThe retry step between the client and the queue \
                    is planned work for the next quarter.\nIt is not in the diagram yet."
            .to_string();
        Ok(low_core::attach::TextPart {
            text,
            from: 1,
            to: 4,
            of: 4,
        })
    }
}

/// The attach screen with the given inspector state, its view changed by `view`; the
/// session's files come from [`ScreenFiles`].
fn attach_harness_with(
    set: impl FnOnce(&mut AppModel),
    view: impl FnOnce(&mut SessionUi),
) -> Harness<'static, App> {
    harness_view(
        Screen::Attach,
        set,
        |_| {},
        |v| {
            v.set_files(std::sync::Arc::new(ScreenFiles {
                dir: scratch().join("thumbs"),
            }));
            view(v)
        },
    )
}

/// The attach screen with the inspector closed (as the fixture has it).
fn attach_harness(view: impl FnOnce(&mut SessionUi)) -> Harness<'static, App> {
    attach_harness_with(|_| {}, view)
}

/// Attached files (plan-attachments 10, the review against `mockup-attachments.html`), in
/// dark and light (`light-`): `attach-composer` (a tray of three ready files, its total
/// and the meter's share), `attach-choice` (the fixtures' tray: a PDF that waits for a
/// choice), `attach-drop` (files dragged over the chat), `attach-transcript` (the sent
/// message's files above its bubble), `attach-preview` (the preview sheet on the PDF),
/// `attach-context` (the Context tab's files) and `attach-settings` (Settings › General's
/// Attached files).
#[test]
#[ignore = "draws the attachment captures: needs a GPU, writes PNGs (see the header)"]
fn the_attach_screens_are_drawn_to_png() {
    for light in [false, true] {
        LIGHT.store(light, Ordering::Relaxed);
        let prefix = if light { "light-" } else { "" };
        let mut h = attach_harness(|v| v.set_tray(ready_tray()));
        write(&mut h, &format!("{prefix}attach-composer"));
        let mut h = attach_harness(|v| v.set_tray(fixtures::attach_tray()));
        write(&mut h, &format!("{prefix}attach-choice"));
        let mut h = attach_harness(|v| {
            v.hold_drag(Some(vec![
                Some("/tmp/shot.png".into()),
                Some("/tmp/report.pdf".into()),
            ]))
        });
        for _ in 0..30 {
            h.step();
        }
        write(&mut h, &format!("{prefix}attach-drop"));
        let mut h = attach_harness(|_| {});
        for _ in 0..30 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        h.run_ok();
        write(&mut h, &format!("{prefix}attach-transcript"));
        let mut h = attach_harness(|_| {});
        let ctx = h.ctx.clone();
        if let Some((v, _, _)) = h.state_mut().session.as_mut() {
            let items = fixtures::attach_files()
                .into_iter()
                .map(|f| low_app::ui::session::preview::Item {
                    blob: f.blob,
                    name: f.name,
                    kind: f.kind,
                    facts: "PDF · 12 pages · as text".into(),
                    pages: f.facts.pages,
                })
                .collect();
            v.preview(&ctx, items, 2, 3);
        }
        for _ in 0..30 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        h.run_ok();
        write(&mut h, &format!("{prefix}attach-preview"));
        let mut h = attach_harness_with(
            |m| {
                let _ = low_view::app::reduce(
                    m,
                    AppAction::Ui(UiAction::ShowInspector(InspectorTab::Context)),
                );
            },
            |_| {},
        );
        write(&mut h, &format!("{prefix}attach-context"));
        let mut h = harness(Screen::Workspace, |m| {
            let _ = low_view::app::reduce(
                m,
                AppAction::Ui(UiAction::OpenSettings(
                    low_view::app::SettingsSection::General,
                )),
            );
        });
        low_app::ui::pages::settings::general::Storage::put(
            &h.ctx,
            low_app::ui::pages::settings::general::Storage {
                usage: low_core::attach::StoreUsage {
                    files: 37,
                    bytes: 214 * 1024 * 1024,
                    unused_files: 12,
                    unused_bytes: 80 * 1024 * 1024,
                },
                sweep: false,
                read: true,
            },
        );
        for _ in 0..10 {
            h.step();
        }
        h.run_ok();
        write(&mut h, &format!("{prefix}attach-settings"));
    }
    LIGHT.store(false, Ordering::Relaxed);
}

/// A web search running (`low_view::fixtures::live_search_session` on the workspace screen):
/// its step open, the first search done and the second live. `egui-live-search.png` and
/// `egui-light-live-search.png`.
#[test]
#[ignore = "draws a capture: needs a GPU, writes PNGs (see the header)"]
fn the_live_search_is_drawn_to_png() {
    for (light, name) in [(false, "live-search"), (true, "light-live-search")] {
        LIGHT.store(light, Ordering::Relaxed);
        let mut h = harness_with(
            Screen::Workspace,
            |_| {},
            |s| *s = fixtures::live_search_session(),
        );
        h.run_ok();
        if h.query_by_label("Web search: rust 2027 gen blocks")
            .is_none()
        {
            h.get_by_label("Searched the web 2 times").click();
            h.run_ok();
        }
        // Long enough for the messages to finish rising in.
        for _ in 0..240 {
            h.step();
        }
        write(&mut h, name);
    }
    LIGHT.store(false, Ordering::Relaxed);
}

/// Select a row of the Agents tab (and open what holds it), then let the frames settle.
fn select_agent(h: &mut Harness<'static, App>, key: &str) {
    if let Some((view, inspector, _)) = h.state_mut().session.as_mut() {
        inspector.agents.select(&view.state.agents, key);
    }
    for _ in 0..10 {
        h.step();
    }
    h.run_ok();
}

/// The Agents tab (plan-parallel-agents 4.3; the mockup's section 5), in dark and light
/// (`light-`): `agents` (the batch live, the sub-agent that waits selected),
/// `agents-history` (the turn over: a done, a failed, a stopped one, the first selected),
/// `agents-step` (a step of it selected) and `agents-empty` (asked for in a session with
/// none).
#[test]
#[ignore = "draws the Agents tab's captures: needs a GPU, writes PNGs (see the header)"]
fn the_agents_tab_is_drawn_to_png() {
    use low_types::{AgentLimit, AgentStatus};
    for light in [false, true] {
        LIGHT.store(light, Ordering::Relaxed);
        let prefix = if light { "light-" } else { "" };
        let mut h = harness(Screen::Agents, |_| {});
        select_agent(&mut h, &format!("agent/{}", fixtures::AGENTS_WAITING));
        write(&mut h, &format!("{prefix}agents"));

        // The turn ended: every sub-agent of it ended too.
        let ended = |s: &mut AppState| {
            let now = fixtures::NOW as u64 * 1000;
            let nodes: Vec<_> = s.agents.iter().map(|e| e.node.clone()).collect();
            for mut n in nodes.into_iter().filter(|n| n.turn == 6) {
                n.ended_ms = Some(now);
                n.started_ms = n.started_ms.or(Some(now - 30_000));
                n.phase = None;
                n.pending.clear();
                match n.call.as_str() {
                    "toolu_01" => n.status = AgentStatus::Done,
                    "toolu_02" => {
                        n.status = AgentStatus::Failed;
                        n.error = Some("the provider limited requests".into());
                    }
                    "toolu_03" => {
                        n.status = AgentStatus::Stopped;
                        n.limit = Some(AgentLimit::Steps(25));
                    }
                    _ => {
                        n.status = AgentStatus::Stopped;
                        n.started_ms = None;
                        n.limit = Some(AgentLimit::TurnTokens(1_000_000));
                    }
                }
                s.agents.put(n);
            }
            s.busy = false;
            s.pending.clear();
        };
        let mut h = harness_with(Screen::Agents, |_| {}, ended);
        select_agent(&mut h, "agent/toolu_01");
        write(&mut h, &format!("{prefix}agents-history"));
        let mut h = harness_with(Screen::Agents, |_| {}, ended);
        select_agent(&mut h, "agent/toolu_02");
        let step = h
            .state()
            .session
            .as_ref()
            .and_then(|(v, _, _)| v.state.agents.get("toolu_02"))
            .and_then(|e| e.steps.first())
            .map(|s| s.id.clone())
            .expect("a step");
        select_agent(&mut h, &format!("step/toolu_02/{step}"));
        write(&mut h, &format!("{prefix}agents-step"));

        let mut h = harness(Screen::Workspace, |m| {
            let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::ShowAgents));
        });
        if let Some((_, inspector, _)) = h.state_mut().session.as_mut() {
            inspector.agents.ask();
        }
        for _ in 0..10 {
            h.step();
        }
        h.run_ok();
        write(&mut h, &format!("{prefix}agents-empty"));
    }
    LIGHT.store(false, Ordering::Relaxed);
}
