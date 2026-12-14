//! The session view, driven headlessly through its accessibility tree (no window, no GPU).
//! Run with `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    ApprovalRequest, ContextMeter, Event, ModelRef, Op, PermissionMode, PreviewKind, RequestId,
    SessionId, SessionInfo, SessionStats, Snapshot, ToolCall, ToolKind,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
    }
}

fn snapshot(busy: bool) -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("test-session".into()),
            cwd: "/projects/demo".into(),
            title: None,
            created: "2026-11-27T10:00:00Z".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("mock", "demo"),
        reasoning: None,
        reasoning_control: None,
        stats: SessionStats::default(),
        server: None,
        busy,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

fn options() -> GuiOptions {
    let dir = std::env::temp_dir().join(format!("low-app-ui-test-{}", std::process::id()));
    GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
    }
}

fn harness(busy: bool, rec: &Recorder) -> Harness<'static, SessionUi> {
    let ui = SessionUi::new(&snapshot(busy), Box::new(rec.clone()), options());
    Harness::builder()
        .with_size(egui::vec2(1100.0, 720.0))
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
}

fn root_repaint_delay(h: &Harness<'_, SessionUi>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

#[test]
fn send_is_enabled_only_with_text_and_sends_the_message() {
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    h.run();
    assert!(h.get_by_label("Send").accesskit_node().is_disabled());

    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput)
        .type_text("fix the failing test");
    h.run();
    assert!(!h.get_by_label("Send").accesskit_node().is_disabled());

    h.get_by_label("Send").click();
    h.run();
    let ops = rec.0.lock().unwrap();
    assert!(
        matches!(&ops[..], [Op::UserMessage { text, .. }] if text == "fix the failing test"),
        "{ops:?}"
    );
    drop(ops);
    // The composer is empty again.
    assert!(h.get_by_label("Send").accesskit_node().is_disabled());
}

/// Commands about the window ask the shell: `/help` the list of shortcuts, `/tui` the
/// terminal view, `/quit` to quit; the view has no header or side panel of its own.
#[test]
fn window_commands_go_to_the_shell() {
    use low_app::session_ui::SessionRequest;
    use low_view::app::{SettingsSection, UiAction, ViewMode};
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    h.run();
    assert!(
        h.query_by_role(Role::ComboBox).is_none(),
        "no theme picker of its own"
    );
    let send = |h: &mut Harness<'_, SessionUi>, line: &str| {
        h.get_by_role(Role::MultilineTextInput).focus();
        h.run();
        h.get_by_role(Role::MultilineTextInput).type_text(line);
        h.run();
        h.get_by_label("Send").click();
        h.run();
        h.state_mut().take_requests()
    };
    assert_eq!(
        send(&mut h, "/help"),
        [SessionRequest::Ui(UiAction::OpenSettings(
            SettingsSection::Keybindings
        ))]
    );
    let id = h.state().state.session.id.clone();
    assert_eq!(
        send(&mut h, "/tui"),
        [SessionRequest::Ui(UiAction::SetView {
            id,
            view: ViewMode::Terminal
        })]
    );
    assert_eq!(
        send(&mut h, "/quit"),
        [SessionRequest::Ui(UiAction::Invoke(
            low_view::keymap::Action::Quit
        ))]
    );
    // `/settings` and `/config` open the app's Settings, at the section the word names or
    // searching for it; `/models` the model manager, on its view.
    use low_view::app::ModelsView;
    use low_view::app::settings::SettingsAction;
    assert_eq!(
        send(&mut h, "/settings"),
        [SessionRequest::Ui(UiAction::OpenSettings(
            SettingsSection::General
        ))]
    );
    assert_eq!(
        send(&mut h, "/config prov"),
        [SessionRequest::Ui(UiAction::OpenSettings(
            SettingsSection::Providers
        ))]
    );
    assert_eq!(
        send(&mut h, "/settings cache"),
        [
            SessionRequest::Ui(UiAction::OpenSettings(SettingsSection::General)),
            SessionRequest::Ui(UiAction::Settings(SettingsAction::Search("cache".into())))
        ]
    );
    assert_eq!(
        send(&mut h, "/models discover"),
        [SessionRequest::Ui(UiAction::OpenModels(
            ModelsView::Discover
        ))]
    );
    assert_eq!(
        send(&mut h, "/models"),
        [SessionRequest::Ui(UiAction::OpenModels(
            ModelsView::Library
        ))]
    );
    // `/skills`: General, where the app keeps its skills.
    assert_eq!(
        send(&mut h, "/skills"),
        [SessionRequest::Ui(UiAction::OpenSettings(
            SettingsSection::General
        ))]
    );
    // `/mode allow-all` asks first, through the same confirmation as the mode menu.
    let session = h.state().state.session.id.clone();
    assert_eq!(
        send(&mut h, "/mode allow-all"),
        [SessionRequest::Ui(UiAction::Permissions(
            low_view::app::permissions::PermissionsAction::Choose { session }
        ))]
    );
    assert!(rec.0.lock().unwrap().is_empty());
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("not read".into())
    }
}

/// Files dropped on the chat area become `@path` mentions at the caret, relative to the
/// session's folder when inside it, ten at most; while dragged, the composer says what a
/// drop does (ui-spec.md 7.4).
#[test]
fn dropped_files_become_mentions_in_the_composer() {
    use low_app::session_ui::SessionRequest;
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    h.run();
    let cwd = h.state().state.session.cwd.clone();
    h.input_mut().hovered_files = vec![egui::HoveredFile {
        path: Some(format!("{cwd}/src/lexer.rs").into()),
        mime: String::new(),
    }];
    h.step();
    assert!(
        h.query_by_label_contains("Drop to mention 1 file")
            .is_some()
    );
    h.input_mut().hovered_files.clear();
    h.input_mut().dropped_files = vec![
        Arc::new(Dropped(format!("{cwd}/src/lexer.rs").into())),
        Arc::new(Dropped(format!("{cwd}/notes.txt").into())),
    ];
    h.run();
    assert_eq!(h.state().draft(), "@src/lexer.rs @notes.txt ");
    // More than ten: ten go in, and a toast says how many were left out.
    h.input_mut().dropped_files = (0..12)
        .map(|i| {
            Arc::new(Dropped(format!("{cwd}/f{i}.txt").into()))
                as Arc<dyn egui::DroppedFile + Send + Sync>
        })
        .collect();
    h.run();
    assert_eq!(h.state().draft().matches("@f").count(), 10);
    assert_eq!(
        h.state_mut().take_requests(),
        [SessionRequest::Toast("2 files were left out".into())]
    );
}

#[test]
fn an_idle_session_stops_drawing() {
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    // `run` panics if the UI keeps asking for frames.
    let frames = h.run();
    assert!(frames <= 4, "settled after {frames} frames");
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "no repaint scheduled"
    );
}

#[test]
fn a_busy_session_redraws_at_a_few_frames_a_second() {
    let rec = Recorder::default();
    let mut h = harness(true, &rec);
    h.run_steps(3);
    assert!(h.query_by_label("Working").is_some(), "spinner shown");
    let delay = root_repaint_delay(&h);
    assert!(
        delay >= Duration::from_millis(30) && delay < Duration::from_secs(1),
        "next frame in {delay:?}"
    );
    h.get_by_label("Stop").click();
    h.run_steps(2);
    assert!(
        rec.0
            .lock()
            .unwrap()
            .iter()
            .any(|op| matches!(op, Op::Interrupt))
    );
}

#[test]
fn a_session_waiting_for_approval_does_not_redraw() {
    let rec = Recorder::default();
    let mut h = harness(true, &rec);
    let request = ApprovalRequest {
        id: RequestId(1),
        call: ToolCall {
            id: "call-1".into(),
            name: "write".into(),
            input: serde_json::json!({"path": "notes.txt", "content": "hi"}),
        },
        kind: ToolKind::Edit,
        title: "write notes.txt".into(),
        label: None,
        preview: Some("+hi".into()),
        preview_kind: PreviewKind::Diff,
        risk: Vec::new(),
        suggested_rule: None,
        scopes: Vec::new(),
        rules: Vec::new(),
        why: None,
        agent: None,
    };
    h.state_mut().apply(&Event::ApprovalRequested(request));
    h.run();
    assert!(h.query_by_label("Allow once").is_some(), "approval shown");
    assert!(h.query_by_label("Working").is_none(), "no spinner");
    assert_eq!(root_repaint_delay(&h), Duration::MAX, "no timer");
}

/// The model picker lists every model to choose, grouped as `models.list` says, a local
/// model with the price of a switch; a choice switches the session in place, and "Manage
/// models" asks the shell for the model manager.
#[test]
fn the_model_picker_switches_the_session_in_place() {
    use low_app::session_ui::SessionRequest;
    use low_app::ui::session::pickers::ModelChoice;
    use low_types::{ModelRow, ModelRowSource};
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    let row = |id: &str, name: &str, group: &str, source| ModelRow {
        hint: None,
        id: id.into(),
        name: name.into(),
        provider: id.split('/').next().unwrap().into(),
        group: group.into(),
        source,
        state: None,
        fit: None,
        read_tps: Some(120.0),
    };
    let rows = [
        row("mock/demo", "demo", "Mock", ModelRowSource::ApiKey),
        row(
            "local/granite-4.2-3b",
            "granite-4.2-3b",
            "Local models",
            ModelRowSource::Local,
        ),
        row(
            "chatgpt/gpt-6.2-sol",
            "GPT-6.2 Sol",
            "ChatGPT plan · ada@example.com",
            ModelRowSource::ChatgptPlan,
        ),
    ];
    let choices = rows
        .iter()
        .map(|r| ModelChoice::of_row(r, (r.source == ModelRowSource::Local).then_some("Fits")))
        .collect();
    h.state_mut().set_models(choices);
    // A turn was had: 18K tokens to read again.
    h.state_mut()
        .apply(&Event::ItemCommitted(low_types::TranscriptItem {
            id: low_types::ItemId(1),
            epoch: 0,
            turn: 1,
            origin: low_types::Origin::User,
            message: low_types::Message::user_text("hello"),
            tokens: Default::default(),
            shown: Default::default(),
        }));
    h.state_mut().apply(&Event::Context(ContextMeter {
        used: 18_000,
        window: 32_768,
        ..Default::default()
    }));
    h.run();
    h.get_by_role_and_label(Role::Button, "Model").click();
    h.run();
    assert!(h.query_by_label("ChatGPT plan · ada@example.com").is_some());
    let local = h.get_by_role_and_label(Role::MenuItemRadio, "granite-4.2-3b");
    assert_eq!(
        local.accesskit_node().description().as_deref(),
        Some("Re-reads 18K tokens · about 2.5 min")
    );
    local.click();
    h.run();
    assert_eq!(
        rec.0.lock().unwrap().as_slice(),
        [Op::SetModel {
            model: ModelRef::new("local", "granite-4.2-3b")
        }]
    );
    // "Manage models": for the shell.
    h.get_by_role_and_label(Role::Button, "Model").click();
    h.run();
    h.get_by_role_and_label(Role::MenuItemRadio, "Manage models")
        .click();
    h.run();
    assert_eq!(
        h.state_mut().take_requests(),
        [SessionRequest::ManageModels]
    );
}

/// The workspace mockup as the shell draws it (as `tests/outline.rs` builds it).
struct Workspace {
    model: low_view::app::AppModel,
    cache: low_app::ui::UiCache,
    session: (SessionUi, low_app::ui::inspector::InspectorUi),
    actions: Vec<low_app::ui::inspector::InspectorAction>,
}

fn workspace(width: f32) -> Harness<'static, Workspace> {
    let st = low_view::fixtures::screen(low_view::fixtures::Screen::Workspace);
    let state = st.session.expect("the workspace has a session");
    let mut view = SessionUi::new(&snapshot(true), Box::new(Recorder::default()), options());
    view.set_embedded(true);
    view.state = state;
    let app = Workspace {
        model: st.model,
        cache: Default::default(),
        session: (view, Default::default()),
        actions: Vec::new(),
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(width, 932.0))
        .with_max_steps(20)
        .build_ui_state(
            |ui, app: &mut Workspace| {
                let (view, inspector) = &mut app.session;
                let on = low_app::ui::frame::OnScreen {
                    view,
                    term: None,
                    inspector,
                    actions: &mut app.actions,
                    server_log: None,
                };
                let _ = low_app::ui::frame(ui, &app.model, &mut app.cache, Some(on));
                low_app::ui::end_frame(ui.ctx());
            },
            app,
        );
    h.run_ok();
    h
}

/// The header's chip is the neutral "Review 4" (the files changed), its counts in words in
/// its value and tooltip, never in colour in the chrome (ui-spec.md 6.1.2, D6).
#[test]
fn the_header_chip_says_review_and_the_number_of_files() {
    let h = workspace(1440.0);
    let chip = h.get_by_role_and_label(Role::Button, "Review");
    assert_eq!(
        chip.value().as_deref(),
        Some("4 files, 42 added, 90 removed")
    );
    let id = h.state().model.active.clone().expect("a session on screen");
    let facts = h.state().model.facts(&id);
    assert_eq!(low_app::ui::header::chip_label(&facts), "Review 4");
}

/// Steps are titled by their calls, not by the prose above them; the waiting step draws no
/// meta and is spoken as "waiting", with no plan chip; its tool row does not repeat "waiting for approval"
/// (ui-spec.md 5.20, plan-design-pass 2.3).
#[test]
fn steps_are_titled_by_their_calls_and_the_waiting_one_is_quiet() {
    let h = workspace(1440.0);
    let done = h.get_by_role_and_label(Role::Button, "Edited src/lexer.rs, ran cargo test parser");
    assert_eq!(done.value().as_deref(), Some("2 actions · 0:02"));
    let waiting = h.get_by_role_and_label(Role::Button, "Edited tests/parser.rs");
    assert_eq!(
        waiting.value().as_deref(),
        Some("waiting"),
        "spoken as waiting: no live, no 4 of 5"
    );
    // No step repeats the first sentence of the prose above it.
    assert!(
        h.query_by_role_and_label(
            Role::Button,
            "The fix works: the newline now comes before the next identifier"
        )
        .is_none()
    );
    let row = h.get_by_role_and_label(Role::Button, "edit tests/parser.rs");
    assert_eq!(row.value().as_deref(), Some("waiting for approval"));
}

// ---------------------------------------------------------------------------------------
// The general harness in the session view (plan-finish EGUI-SESSION)

/// A folder of its own for a test.
fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("low-app-ui-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A small PNG file.
fn png_file(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    let png = low_app::ui::session::png::encode(2, 2, &[200; 16]);
    std::fs::write(&path, png).unwrap();
    path
}

/// A store that answers at once: a picture, a PDF and text are staged with their facts, a
/// video is refused; plans are `low_attach`'s own.
struct FakeFiles;

fn staged(path: &std::path::Path, name: &str) -> Result<low_types::StagedFile, String> {
    use low_types::{BlobId, FileFacts, FileKind, StagedFile};
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let blob = BlobId(format!("{:064x}", u128::from(hash)));
    let (kind, media, facts) = match ext.as_str() {
        "png" => (
            FileKind::Image,
            "image/png",
            FileFacts {
                width: Some(1456),
                height: Some(819),
                ..Default::default()
            },
        ),
        "pdf" => (
            FileKind::Pdf,
            "application/pdf",
            FileFacts {
                pages: Some(12),
                text_layer: Some(true),
                text_bytes: Some(31_880),
                ..Default::default()
            },
        ),
        "mp4" => {
            return Err(format!(
                "{name} is a video. LOW does not read audio or video."
            ));
        }
        _ => (
            FileKind::Text,
            "text/plain",
            FileFacts {
                lines: Some(212),
                text_bytes: Some(9_000),
                ..Default::default()
            },
        ),
    };
    Ok(StagedFile {
        blob,
        name: name.to_string(),
        media_type: media.into(),
        kind,
        bytes: 412_300,
        facts,
        thumb: None,
    })
}

impl low_tui::FileHost for FakeFiles {
    fn stage(&self, path: std::path::PathBuf, on: Box<dyn Fn(low_tui::Staging) + Send + Sync>) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        on(low_tui::Staging::Done(staged(&path, &name)));
    }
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
    fn sniff(&self, _path: &std::path::Path) -> Option<low_types::FileKind> {
        None
    }
}

impl low_app::ui::session::files::AttachHost for FakeFiles {
    fn stage_as(
        &self,
        path: std::path::PathBuf,
        opts: low_core::attach::StageOpts,
        on: Box<dyn Fn(low_tui::Staging) + Send + Sync>,
    ) {
        let name = opts
            .name
            .unwrap_or_else(|| path.file_name().unwrap().to_string_lossy().into_owned());
        on(low_tui::Staging::Done(staged(&path, &name)));
    }
}

fn with_files(snap: Snapshot, rec: &Recorder) -> Harness<'static, SessionUi> {
    let mut ui = SessionUi::new(&snap, Box::new(rec.clone()), options());
    ui.set_files(Arc::new(FakeFiles));
    Harness::builder()
        .with_size(egui::vec2(1100.0, 720.0))
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
}

/// A model that reads images and PDFs, with room for them.
fn claude() -> Snapshot {
    let mut snap = snapshot(false);
    snap.model = ModelRef::new("anthropic", "claude-opus-5-5");
    snap.vision = Some(true);
    snap.inputs = Some(low_view::fixtures::attach_inputs());
    snap.meter = ContextMeter {
        window: 1_000_000,
        used: 18_200,
        free: 900_000,
        warn_at: 800_000,
        compact_at: 900_000,
        ..Default::default()
    };
    snap
}

/// "Attach files…" is the add menu's first item with every model; a dropped picture is a
/// tile with its facts and its close, the status line gives the total and the meter the
/// pending share, and the message carries the file.
#[test]
fn files_are_offered_with_every_model_and_go_with_the_message() {
    let rec = Recorder::default();
    let mut h = with_files(snapshot(false), &rec);
    h.run();
    h.get_by_role_and_label(Role::Button, "Add").click();
    h.run();
    assert!(
        h.query_by_label("Attach files…").is_some(),
        "with a text model too"
    );
    h.key_press(egui::Key::Escape);
    h.run();

    let rec = Recorder::default();
    let mut h = with_files(claude(), &rec);
    h.run();
    let dir = scratch("drop");
    let shot = png_file(&dir, "shot.png");
    h.input_mut().hovered_files = vec![egui::HoveredFile {
        path: Some(shot.clone()),
        mime: String::new(),
    }];
    h.step();
    assert!(h.query_by_label_contains("Drop to attach 1 file").is_some());
    h.input_mut().hovered_files.clear();
    h.input_mut().dropped_files = vec![Arc::new(Dropped(shot))];
    h.run();
    let tile = h.get_by_role_and_label(Role::Button, "shot.png, attachment");
    let value = tile
        .accesskit_node()
        .value()
        .unwrap_or_default()
        .to_string();
    assert!(value.starts_with("1456 × 819"), "{value}");
    assert!(value.contains("about 1.6K tok"), "{value}");
    assert!(h.query_by_label("Remove shot.png").is_some());
    assert_eq!(h.state().draft(), "", "a picture is no mention");
    // The total on the status line, and the files' share on the meter.
    assert!(
        h.query_by_label_contains("1 file · ≈ 1.6K tokens")
            .is_some(),
        "the total"
    );
    let meter = h.get_by_role_and_label(Role::Button, "Context");
    assert!(
        meter
            .accesskit_node()
            .value()
            .is_some_and(|v| v.ends_with("the attached files add 1.6K")),
        "{:?}",
        meter.accesskit_node().value()
    );
    // Files alone may be sent.
    assert!(!h.get_by_label("Send").accesskit_node().is_disabled());
    h.get_by_label("Send").click();
    h.run();
    let ops = rec.0.lock().unwrap();
    assert!(
        matches!(&ops[..], [Op::UserMessage { text, images, files }]
            if text.is_empty() && images.is_empty() && files.len() == 1),
        "{ops:?}"
    );
    drop(ops);
    assert!(h.state().tray().is_empty());
    assert!(h.query_by_label("shot.png, attachment").is_none());
}

/// A picture for a model that does not read images waits for a choice: its tile says why,
/// a choice row offers the way out, Send waits and says why, and "Remove" takes it back.
#[test]
fn a_file_the_model_cannot_take_waits_for_a_choice_and_holds_send() {
    let rec = Recorder::default();
    let mut h = with_files(snapshot(false), &rec);
    h.run();
    let dir = scratch("choice");
    let shot = png_file(&dir, "shot.png");
    h.input_mut().dropped_files = vec![Arc::new(Dropped(shot))];
    h.run();
    let tile = h.get_by_role_and_label(Role::Button, "shot.png, attachment");
    assert_eq!(
        tile.accesskit_node().value().as_deref(),
        Some("needs a choice: this model does not read images")
    );
    assert!(h.query_by_label("shot.png needs a choice").is_some());
    assert!(h.query_by_label("Choose another model").is_some());
    assert!(
        h.query_by_label_contains("Choose how to send shot.png")
            .is_some()
    );
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput)
        .type_text("what is this?");
    h.run();
    assert!(h.get_by_label("Send").accesskit_node().is_disabled());
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(rec.0.lock().unwrap().is_empty(), "Enter waits too");
    // The row's Remove takes the file back, and the message may go.
    let group = h.get_by_label("shot.png needs a choice");
    group.get_by_role_and_label(Role::Button, "Remove").click();
    h.run();
    assert!(h.state().tray().is_empty());
    assert!(!h.get_by_label("Send").accesskit_node().is_disabled());
}

/// The tray's keys: Tab from the text goes to the first tile, Right to the next, Delete
/// removes the tile (focus to the one left), Esc goes back to the text.
#[test]
fn the_trays_keys_move_remove_and_go_back_to_the_text() {
    let rec = Recorder::default();
    let mut h = with_files(claude(), &rec);
    h.run();
    let dir = scratch("keys");
    h.input_mut().dropped_files = vec![
        Arc::new(Dropped(png_file(&dir, "a.png"))),
        Arc::new(Dropped(png_file(&dir, "b.png"))),
    ];
    h.run();
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.get_by_label("a.png, attachment").is_focused());
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert!(h.get_by_label("b.png, attachment").is_focused());
    h.key_press(egui::Key::Delete);
    h.run();
    assert!(h.query_by_label("b.png, attachment").is_none());
    assert!(h.get_by_label("a.png, attachment").is_focused());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.get_by_role(Role::MultilineTextInput).is_focused());
    assert_eq!(h.state().tray().len(), 1, "Esc removes nothing");
}

/// A file LOW cannot read is not added: the status line gives the reason.
#[test]
fn a_file_low_cannot_read_is_not_added_and_the_status_line_says_why() {
    let rec = Recorder::default();
    let mut h = with_files(claude(), &rec);
    h.run();
    let dir = scratch("refuse");
    let clip = dir.join("clip.mp4");
    std::fs::write(&clip, b"not a video").unwrap();
    h.input_mut().dropped_files = vec![Arc::new(Dropped(clip))];
    h.run();
    assert_eq!(
        h.state().refusal(),
        Some("clip.mp4 is a video. LOW does not read audio or video.")
    );
    assert!(h.state().tray().is_empty());
    assert!(
        h.query_by_label_contains("LOW does not read audio or video")
            .is_some()
    );
}

/// Long pasted text is a "Pasted text" file; short text goes in the box.
#[test]
fn long_pasted_text_becomes_a_file() {
    let rec = Recorder::default();
    let mut h = with_files(claude(), &rec);
    h.state_mut().set_paste_dir(scratch("paste-text"));
    h.run();
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    let long: String = (0..80).map(|i| format!("line {i}\n")).collect();
    h.input_mut().events.push(egui::Event::Paste(long));
    h.run();
    assert!(h.query_by_label("Pasted text, attachment").is_some());
    assert_eq!(h.state().draft(), "");
    h.input_mut()
        .events
        .push(egui::Event::Paste("short".into()));
    h.run();
    assert_eq!(h.state().draft(), "short");
}

/// A pasted picture is written as a PNG and staged as "Pasted image".
#[test]
fn a_pasted_picture_is_a_pasted_image_tile() {
    let rec = Recorder::default();
    let mut h = with_files(claude(), &rec);
    h.state_mut().set_paste_dir(scratch("paste-image"));
    h.run();
    let image = Arc::new(egui::ColorImage::new(
        [8, 8],
        vec![egui::Color32::from_rgb(200, 10, 10); 64],
    ));
    h.input_mut().events.push(egui::Event::PasteImage(image));
    let start = std::time::Instant::now();
    while h.state().tray().files.iter().any(|f| f.reading())
        && start.elapsed() < Duration::from_secs(10)
    {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    h.run();
    assert!(h.query_by_label("Pasted image, attachment").is_some());
    assert!(rec.0.lock().unwrap().is_empty());
}

/// A queued message's "Send now" steers the running turn with it; "Take back" follows it.
#[test]
fn send_now_steers_the_running_turn_with_the_queued_message() {
    let rec = Recorder::default();
    let mut snap = snapshot(true);
    snap.queued = vec![low_types::QueuedMessage {
        id: low_types::QueueId(3),
        text: "Also run clippy once the tests pass".into(),
    }];
    let ui = SessionUi::new(&snap, Box::new(rec.clone()), options());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 720.0))
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui);
    h.step();
    h.step();
    let now = h.get_by_role_and_label(Role::Button, "Send now");
    assert_eq!(
        now.accesskit_node().value().as_deref(),
        Some("Also run clippy once the tests pass")
    );
    now.click();
    h.step();
    h.step();
    assert_eq!(
        rec.0.lock().unwrap().as_slice(),
        [Op::Steer {
            text: "Also run clippy once the tests pass".into(),
            queued: Some(low_types::QueueId(3)),
        }]
    );
}

/// A new session asks for nothing: no profile to choose, the composer ready to type.
#[test]
fn the_new_session_state_offers_no_profiles() {
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::RadioGroup, "Profile")
            .is_none()
    );
    for name in ["Code", "General", "Research"] {
        assert!(
            h.query_by_role_and_label(Role::RadioButton, name).is_none(),
            "{name}"
        );
    }
    assert!(
        h.query_by_label_contains("Explain how this project is organised")
            .is_some()
    );
    assert!(h.state_mut().take_requests().is_empty());
}

/// The mode menu is 320 wide, so its descriptions wrap instead of being cut.
#[test]
fn the_mode_menu_is_the_pickers_width() {
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    h.run();
    h.get_by_role_and_label(Role::Button, "Permission mode")
        .click();
    h.run();
    // An item is the menu's width less its padding and outline (2 x 5).
    let w = h
        .get_by_role_and_label(Role::MenuItemRadio, "Accept edits")
        .rect()
        .width();
    assert!((w - 310.0).abs() < 1.5, "an item is {w} wide");
}
