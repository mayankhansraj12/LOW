//! The window: eframe, the renderer, the folder picker, and the `low-app` program.

use crate::bus::{STREAM_FRAME, is_delta};
use crate::effects::Picker;
use crate::fx_ipc::{self, Raise, Started};
use crate::persist;
use crate::session_ui::{GuiExit, GuiOptions, OpSink, SessionUi};
use crate::setup::Setup;
use crate::shell::{Shell, ShellOptions, ShellParts};
use anyhow::Context as _;
use eframe::egui;
use low_core::config::{self, Paths};
use low_core::engine::EngineHandle;
use low_core::host::{Host, HostConfig};
use low_core::models::Machine;
use low_core::secrets::Keys;
use low_core::wiring::{ModelRequest, Target};
use low_types::{Event, SessionId, Snapshot};
use low_view::app::{AppAction, AppModel, Outcome, SavedState, UiAction, WindowSize};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Which renderer to use: `LOW_RENDERER=glow|wgpu`, else Metal (wgpu) on macOS and
/// OpenGL (glow) elsewhere, since GL 2.0 runs on the oldest GPUs.
pub fn renderer() -> (eframe::Renderer, &'static str) {
    let want = std::env::var("LOW_RENDERER").unwrap_or_default();
    #[cfg(any(target_os = "macos", windows))]
    if want == "wgpu" {
        return (eframe::Renderer::Wgpu, "wgpu");
    }
    if want == "glow" {
        return (eframe::Renderer::Glow, "glow");
    }
    #[cfg(target_os = "macos")]
    {
        (eframe::Renderer::Wgpu, "wgpu")
    }
    #[cfg(not(target_os = "macos"))]
    {
        (eframe::Renderer::Glow, "glow")
    }
}

fn native_options(title: &str, size: [f32; 2]) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("low")
            .with_inner_size(size)
            .with_min_inner_size([560.0, 380.0]),
        renderer: renderer().0,
        ..Default::default()
    }
}

const DEFAULT_SIZE: [f32; 2] = [1120.0, 760.0];

/// The operating system's file dialogs.
pub struct NativePicker;

impl Picker for NativePicker {
    fn pick_folder(&self) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title("Choose a project folder");
        if let Some(home) = std::env::home_dir() {
            d = d.set_directory(home);
        }
        d.pick_folder()
    }

    fn pick_model_file(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Choose a model file")
            .add_filter("GGUF model", &["gguf"])
            .pick_file()
    }

    fn pick_program(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Locate llama-server")
            .pick_file()
    }
}

// ---------------------------------------------------------------------------------------
// One session in a window, for `low gui`.

/// Engine events, handed from the tokio side to the UI thread.
type Inbox = Arc<Mutex<Vec<Event>>>;

fn pump(
    rt: &tokio::runtime::Handle,
    ctx: egui::Context,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<Event>,
) -> Inbox {
    let inbox: Inbox = Arc::new(Mutex::new(Vec::new()));
    let tx = inbox.clone();
    rt.spawn(async move {
        while let Some(ev) = rx.recv().await {
            let delta = is_delta(&ev);
            tx.lock().unwrap().push(ev);
            if delta {
                ctx.request_repaint_after(STREAM_FRAME);
            } else {
                ctx.request_repaint();
            }
        }
    });
    inbox
}

struct Window {
    ui: SessionUi,
    inbox: Inbox,
    exit: Arc<Mutex<GuiExit>>,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let events: Vec<Event> = std::mem::take(&mut *self.inbox.lock().unwrap());
        for e in &events {
            self.ui.apply(e);
        }
        self.ui.show(ui);
        if let Some(how) = self.ui.exit() {
            *self.exit.lock().unwrap() = how;
        }
    }
}

/// One session in a window, for `low gui` (the terminal program with the `gui` feature).
/// Blocks until the window closes; must run on the main thread.
pub fn run_single(
    handle: EngineHandle,
    rt: tokio::runtime::Handle,
    snapshot: Snapshot,
    rx: tokio::sync::mpsc::UnboundedReceiver<Event>,
    opts: GuiOptions,
) -> anyhow::Result<GuiExit> {
    let sink: Box<dyn OpSink> = Box::new(handle);
    let exit = Arc::new(Mutex::new(GuiExit::Closed));
    let exit_out = exit.clone();
    let title = format!("LOW · {}", snapshot.model);
    eframe::run_native(
        "LOW",
        native_options(&title, DEFAULT_SIZE),
        Box::new(move |cc| {
            let inbox = pump(&rt, cc.egui_ctx.clone(), rx);
            Ok(Box::new(Window {
                ui: SessionUi::new(&snapshot, sink, opts),
                inbox,
                exit,
            }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("cannot open the window: {e}"))?;
    let result = *exit_out.lock().unwrap();
    Ok(result)
}

/// A small window that shows a message, for errors before the app can start.
fn show_message(title: &str, text: String) -> anyhow::Result<()> {
    let title = title.to_string();
    eframe::run_ui_native(
        &title.clone(),
        native_options(&title, [560.0, 380.0]),
        move |ui, _frame| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.add_space(12.0);
                ui.heading(&title);
                ui.add_space(8.0);
                ui.label(&text);
                ui.add_space(12.0);
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        },
    )
    .map_err(|e| anyhow::anyhow!("cannot open the window: {e}"))
}

// ---------------------------------------------------------------------------------------
// The app.

fn shell_options(paths: &Paths, cfg: &config::Config) -> ShellOptions {
    let prefs_file = paths.state.join("ui.toml");
    let prefs = low_view::UiPrefs::load(&prefs_file);
    let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = low_view::theme::load(&paths.themes_dir(), &name)
        .unwrap_or_else(|_| low_view::theme::low_dark());
    ShellOptions {
        theme,
        themes_dir: paths.themes_dir(),
        prefs,
        prefs_file,
        auto_allowed: false,
    }
}

struct ShellWindow {
    shell: Shell,
    host: Host,
    rt: tokio::runtime::Handle,
    /// Set once the host has been shut down.
    stopped: Arc<AtomicBool>,
    self_test: Option<SelfTest>,
    /// Another process asked for the window (`low app`, `/app`).
    raise: Raise,
}

impl eframe::App for ShellWindow {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let started = Instant::now();
        if self.raise.take() {
            let ctx = ui.ctx();
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.shell.show(ui);
        if let Some(st) = &mut self.self_test {
            st.after_frame(&mut self.shell, ui.ctx(), started.elapsed());
        }
    }

    // On macOS, Cmd-Q ends the process from inside the event loop, so the work of closing
    // happens here rather than after `run_native` returns.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shell.finish();
        if !self.stopped.swap(true, Ordering::SeqCst) {
            self.rt.block_on(self.host.shutdown());
        }
    }
}

/// Open the shell's window and run it until it closes; the host is shut down at the end
/// (sessions closed, local servers this process started stopped).
fn run_shell(
    shell: Shell,
    window: Option<WindowSize>,
    rt: &tokio::runtime::Runtime,
    host: Host,
    self_test: Option<SelfTest>,
    raise: Raise,
) -> anyhow::Result<()> {
    let size = window
        .filter(|w| w.width >= 400.0 && w.height >= 300.0)
        .map(|w| [w.width, w.height])
        .unwrap_or(DEFAULT_SIZE);
    let stopped = Arc::new(AtomicBool::new(false));
    let app = ShellWindow {
        shell,
        host: host.clone(),
        rt: rt.handle().clone(),
        stopped: stopped.clone(),
        self_test,
        raise,
    };
    let result = eframe::run_native(
        "LOW",
        native_options("LOW", size),
        Box::new(move |_cc| Ok(Box::new(app))),
    );
    if !stopped.swap(true, Ordering::SeqCst) {
        rt.block_on(host.shutdown());
    }
    result.map_err(|e| anyhow::anyhow!("cannot open the window: {e}"))
}

// ---------------------------------------------------------------------------------------
// `--self-test`

/// Measurements for `--self-test`.
struct SelfTest {
    process_start: Instant,
    renderer: &'static str,
    first_frame_ms: Option<f64>,
    frames: u32,
    frame_ms: Vec<f64>,
    stage: Stage,
    idle_frames: u32,
    /// Frames in the idle window caused by input (the pointer moving over the window), with
    /// the few frames egui draws while the pointer comes to rest.
    input_frames: u32,
    /// When the last frame with input was drawn.
    last_input: Option<Instant>,
    /// What asked for the frames in the idle window (file:line and reason).
    idle_causes: std::collections::BTreeMap<String, u32>,
    report: Arc<Mutex<Option<String>>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Waiting for the session to open.
    Opening(Instant),
    Streaming,
    Settling(Instant),
    Idle(Instant),
    Done,
}

const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(500);
const IDLE_WINDOW: Duration = Duration::from_secs(2);
/// Frames this soon after input are counted as caused by it.
const AFTER_INPUT: Duration = Duration::from_millis(250);

fn rss_mb() -> f64 {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else {
        return 0.0;
    };
    let pid = Pid::from_u32(std::process::id());
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    sys.process(pid)
        .map(|p| p.memory() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0)
}

fn p95(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s[((s.len() as f64 * 0.95) as usize).min(s.len() - 1)]
}

impl SelfTest {
    /// Called after each frame; drives the scripted session and the measurements.
    fn after_frame(&mut self, shell: &mut Shell, ctx: &egui::Context, took: Duration) {
        self.frames += 1;
        self.frame_ms.push(took.as_secs_f64() * 1000.0);
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some(self.process_start.elapsed().as_secs_f64() * 1000.0);
        }
        let now = Instant::now();
        match self.stage {
            Stage::Opening(since) => {
                if let Some(view) = shell.active_view() {
                    view.send_user_text("Show me what LOW can draw.");
                    self.stage = Stage::Streaming;
                } else if now - since > OPEN_TIMEOUT {
                    self.stage = Stage::Done;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Stage::Streaming => {
                if let Some(view) = shell.active_view()
                    && !view.state.busy
                    && view.state.cells.len() >= 2
                {
                    self.stage = Stage::Settling(now);
                    ctx.request_repaint_after(SETTLE);
                }
            }
            Stage::Settling(since) => {
                if now - since >= SETTLE {
                    self.stage = Stage::Idle(now);
                    ctx.request_repaint_after(IDLE_WINDOW);
                } else {
                    ctx.request_repaint_after(SETTLE - (now - since));
                }
            }
            Stage::Idle(since) => {
                // Mouse movement and other input legitimately draw frames (and egui draws a
                // few more while the pointer comes to rest); only frames with no recent
                // input and no state change count against the idle budget.
                if ctx.input(|i| !i.raw.events.is_empty() || i.pointer.is_moving()) {
                    self.last_input = Some(now);
                }
                let input = self.last_input.is_some_and(|t| now - t < AFTER_INPUT);
                if now - since < IDLE_WINDOW && input {
                    self.input_frames += 1;
                    ctx.request_repaint_after(IDLE_WINDOW - (now - since));
                } else if now - since < IDLE_WINDOW {
                    // Something asked for a frame while nothing changed.
                    self.idle_frames += 1;
                    for c in ctx.repaint_causes() {
                        let file = c.file.rsplit(['/', '\\']).next().unwrap_or(c.file);
                        *self
                            .idle_causes
                            .entry(format!("{file}:{} {}", c.line, c.reason).trim().to_string())
                            .or_default() += 1;
                    }
                    ctx.request_repaint_after(IDLE_WINDOW - (now - since));
                } else {
                    let causes: Vec<String> = self
                        .idle_causes
                        .iter()
                        .map(|(c, n)| format!("\"{} x{n}\"", c.replace('"', "'")))
                        .collect();
                    let report = format!(
                        "{{\"renderer\":\"{}\",\"first_frame_ms\":{:.0},\"rss_mb\":{:.1},\"idle_frames_2s\":{},\"input_frames_2s\":{},\"frame_ms_p95\":{:.2},\"frames\":{},\"sessions\":{},\"idle_causes\":[{}]}}",
                        self.renderer,
                        self.first_frame_ms.unwrap_or(0.0),
                        rss_mb(),
                        self.idle_frames,
                        self.input_frames,
                        p95(&self.frame_ms),
                        self.frames,
                        shell.view_count(),
                        causes.join(",")
                    );
                    *self.report.lock().unwrap() = Some(report);
                    self.stage = Stage::Done;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Stage::Done => {}
        }
    }
}

const SELF_TEST_REPLY: &str = "## What LOW draws\n\nA reply with **bold**, *italic*, `code` and a list:\n\n- one\n- two\n  - nested\n\n```rust\nfn main() {\n    println!(\"hello from the self-test\");\n}\n```\n\n> A quote, to finish.";

fn mock_target(_req: &ModelRequest) -> anyhow::Result<Target> {
    let mock = low_providers::mock::MockProvider::new([low_providers::mock::MockReply::text(
        SELF_TEST_REPLY,
    )]);
    Ok(Target {
        provider: Arc::new(mock),
        model: "self-test".into(),
        kind: low_types::ProviderKind::Mock,
        label: "mock/self-test".into(),
        thinking: None,
        sampling: Default::default(),
        window: 32_768,
        read_tps: None,
        server: None,
        owned_server: None,
        pricing: None,
    })
}

/// `low-app --self-test`: the app's shell in a real window, with a host whose sessions
/// talk to a scripted model. It opens a session, sends a message, waits for the reply,
/// then prints one line of JSON with start-up time, memory, frame times and whether the
/// idle window kept drawing.
fn self_test(rt: &tokio::runtime::Runtime, process_start: Instant) -> anyhow::Result<ExitCode> {
    let home = std::env::temp_dir().join(format!("low-app-self-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let project = home.join("project");
    std::fs::create_dir_all(&project)?;
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    // A default model, so the app opens on the workspace rather than onboarding.
    config::edit::set_string(&paths, None, "default_model", "mock/self-test")?;
    let cfg = config::load_user(&paths)?;
    let mut hc = HostConfig::new(paths.clone());
    hc.targets = Some(Arc::new(mock_target));
    let (host, events) = {
        let _guard = rt.enter();
        Host::start(hc)
    };
    let project = host.add_project(&project)?;
    let mut shell = Shell::new(
        AppModel::new(true),
        &SavedState::default(),
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            // No keychain and no hardware probe: nothing outside the test folder is read.
            setup: Arc::new(
                Setup::new(paths.clone(), Keys::with_store(&paths, None)).with_machine(Machine {
                    free_mib: 0,
                    about: "self-test".into(),
                }),
            ),
            picker: Arc::new(crate::effects::NoPicker),
            options: shell_options(&paths, &cfg),
            state_file: Some(persist::path(&paths)),
        },
    );
    // What "+ New session" does.
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(project.id))));
    let report = Arc::new(Mutex::new(None));
    let st = SelfTest {
        process_start,
        renderer: renderer().1,
        first_frame_ms: None,
        frames: 0,
        frame_ms: Vec::new(),
        stage: Stage::Opening(Instant::now()),
        idle_frames: 0,
        input_frames: 0,
        last_input: None,
        idle_causes: Default::default(),
        report: report.clone(),
    };
    let result = run_shell(shell, None, rt, host, Some(st), Raise::default());
    let _ = std::fs::remove_dir_all(&home);
    result?;
    match report.lock().unwrap().take() {
        Some(line) => {
            println!("{line}");
            Ok(ExitCode::SUCCESS)
        }
        None => {
            eprintln!("low-app: the self-test window closed before the test finished");
            Ok(ExitCode::from(1))
        }
    }
}

const HELP: &str = "LOW: an AI agent harness that runs well on low-end machines.

Usage: low-app [OPTIONS] [FOLDER]

  FOLDER              a project folder to open and start a session in
  -m, --model MODEL   provider/model for new sessions (default: default_model in config.toml)
  -r, --resume ID     open a saved session (of FOLDER's project, when FOLDER is given)
      --owned-server MODEL
                      adopt the running server of a local model, as if this app started it
      --self-test     open a scripted session, print timings and memory as JSON, exit
  -V, --version       print the version
  -h, --help          print this help

LOW_RENDERER=glow|wgpu picks the renderer.";

/// Low-memory mode for the host: `[app] low_memory`, or on at 8 GB or less when it is
/// `auto` (ui-spec.md 10.3).
fn low_memory(app: &config::AppConfig, total_ram_mib: Option<u64>) -> bool {
    match app.low_memory {
        config::LowMemory::On => true,
        config::LowMemory::Off => false,
        config::LowMemory::Auto => total_ram_mib.is_some_and(|m| m > 0 && m <= 8 * 1024),
    }
}

/// The current folder, when it looks like a project (not `/` from the Dock, not home).
fn useful_cwd() -> Option<PathBuf> {
    let d = std::env::current_dir().ok()?;
    let home = std::env::home_dir();
    (d.parent().is_some() && home.as_deref() != Some(d.as_path())).then_some(d)
}

/// The `low-app` program.
pub fn main(args: Vec<String>, process_start: Instant) -> anyhow::Result<ExitCode> {
    let mut model_arg = None;
    let mut folder: Option<PathBuf> = None;
    let mut resume = None;
    let mut owned_server = None;
    let mut test = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-V" | "--version" => {
                println!("low-app {}", env!("CARGO_PKG_VERSION"));
                return Ok(ExitCode::SUCCESS);
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(ExitCode::SUCCESS);
            }
            "--self-test" => test = true,
            "-m" | "--model" => model_arg = Some(it.next().context("--model needs a value")?),
            "-r" | "--resume" => {
                resume = Some(SessionId(it.next().context("--resume needs a session id")?));
            }
            "--owned-server" => {
                owned_server = Some(it.next().context("--owned-server needs a model id")?);
            }
            s if s.starts_with('-') => anyhow::bail!("unknown option `{s}` (see --help)"),
            s => folder = Some(PathBuf::from(s)),
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    if test {
        return self_test(&rt, process_start);
    }

    let paths = Paths::resolve();
    let cfg = match config::load_user(&paths) {
        Ok(c) => c,
        Err(e) => {
            show_message("LOW cannot read its settings", e.to_string())?;
            return Ok(ExitCode::from(1));
        }
    };
    let folder = folder
        .map(|f| std::fs::canonicalize(&f).with_context(|| format!("cannot open {}", f.display())))
        .transpose()?;
    let started = Started {
        folder: folder.clone(),
        resume,
        owned_server,
    };
    // Another app runs already: it takes what this one was started with.
    if fx_ipc::forward(&rt, &paths, &started) {
        return Ok(ExitCode::SUCCESS);
    }
    // Onboarding when there is no config.toml or no default model in it.
    let has_model = paths.config_file().exists() && cfg.default_model.is_some();
    // Keys live in the OS keychain (unless LOW_KEYCHAIN=off); it is not touched until a
    // key is needed.
    low_core::secrets::use_os_keychain();
    let mut hc = HostConfig::new(paths.clone());
    hc.low_memory = low_memory(&cfg.app, crate::effects::total_ram_mib());
    let (host, events) = {
        let _guard = rt.enter();
        Host::start(hc)
    };
    let state_file = persist::path(&paths);
    let saved = persist::load(&state_file);
    let mut model = AppModel::new(has_model);
    model.new_session_model = model_arg;
    if !has_model {
        model.onboarding.project.path = folder.clone().or_else(useful_cwd);
    }
    let mut shell = Shell::new(
        model,
        &saved,
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            setup: Arc::new(Setup::new(paths.clone(), Keys::new(&paths))),
            picker: Arc::new(NativePicker),
            options: shell_options(&paths, &cfg),
            state_file: Some(state_file),
        },
    );
    let raise = Raise::default();
    if started.resume.is_some() || started.owned_server.is_some() {
        // As a running app takes it: the server adopted, the session opened.
        fx_ipc::serve(&host, &shell.bus(), &raise, started.message());
    } else if has_model && let Some(f) = folder {
        // As if picked with "Open folder…": add it and start a session there.
        shell.dispatch(AppAction::Done(Outcome::FolderPicked(Some(f))));
    }
    // `low app` and `/app` reach this app while it runs.
    let _listener = fx_ipc::listen(
        rt.handle(),
        &paths,
        host.clone(),
        shell.bus(),
        raise.clone(),
    );
    run_shell(shell, saved.window, &rt, host, None, raise)?;
    Ok(ExitCode::SUCCESS)
}
