//! The window: eframe, the renderer, the event pump, and the `low-app` program.

use crate::session_ui::{GuiExit, GuiOptions, OpSink, SessionUi};
use anyhow::Context as _;
use eframe::egui;
use low_core::config::{self, Paths};
use low_core::engine::{self, EngineHandle};
use low_core::wiring::{self, ModelRequest, SessionOptions, Target};
use low_types::{Event, Op, Snapshot};
use std::path::PathBuf;
use std::process::ExitCode;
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

fn native_options(title: &str) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("low")
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([560.0, 380.0]),
        renderer: renderer().0,
        ..Default::default()
    }
}

/// Text arriving token by token is drawn at most this often.
const STREAM_FRAME: Duration = Duration::from_millis(33);

fn is_delta(ev: &Event) -> bool {
    matches!(
        ev,
        Event::TextDelta { .. }
            | Event::ThinkingDelta { .. }
            | Event::ToolInputDelta { .. }
            | Event::ToolOutput { .. }
            | Event::ReadProgress(_)
    )
}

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

/// Measurements for `--self-test`.
struct SelfTest {
    process_start: Instant,
    renderer: &'static str,
    first_frame_ms: Option<f64>,
    frames: u32,
    frame_ms: Vec<f64>,
    stage: Stage,
    idle_frames: u32,
    /// Frames in the idle window caused by input (the pointer moving over the window).
    input_frames: u32,
    /// What asked for the frames in the idle window (file:line and reason).
    idle_causes: std::collections::BTreeMap<String, u32>,
    report: Arc<Mutex<Option<String>>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Start,
    Streaming,
    Settling(Instant),
    Idle(Instant),
    Done,
}

const SETTLE: Duration = Duration::from_millis(500);
const IDLE_WINDOW: Duration = Duration::from_secs(2);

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
    fn after_frame(&mut self, ui: &mut SessionUi, ctx: &egui::Context, frame_ms: f64) {
        self.frames += 1;
        self.frame_ms.push(frame_ms);
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some(self.process_start.elapsed().as_secs_f64() * 1000.0);
        }
        let now = Instant::now();
        match self.stage {
            Stage::Start => {
                ui.send_user_text("Show me what LOW can draw.");
                self.stage = Stage::Streaming;
            }
            Stage::Streaming => {
                if !ui.state.busy && ui.state.cells.len() >= 2 {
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
                // Mouse movement and other input legitimately draw frames; only frames
                // with no input and no state change count against the idle budget.
                let input = ctx.input(|i| !i.raw.events.is_empty() || i.pointer.is_moving());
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
                        "{{\"renderer\":\"{}\",\"first_frame_ms\":{:.0},\"rss_mb\":{:.1},\"idle_frames_2s\":{},\"input_frames_2s\":{},\"frame_ms_p95\":{:.2},\"frames\":{},\"idle_causes\":[{}]}}",
                        self.renderer,
                        self.first_frame_ms.unwrap_or(0.0),
                        rss_mb(),
                        self.idle_frames,
                        self.input_frames,
                        p95(&self.frame_ms),
                        self.frames,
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

struct Window {
    ui: SessionUi,
    inbox: Inbox,
    exit: Arc<Mutex<GuiExit>>,
    self_test: Option<SelfTest>,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let started = Instant::now();
        let events: Vec<Event> = std::mem::take(&mut *self.inbox.lock().unwrap());
        for e in &events {
            self.ui.apply(e);
        }
        self.ui.show(ui);
        if let Some(how) = self.ui.exit() {
            *self.exit.lock().unwrap() = how;
        }
        if let Some(st) = &mut self.self_test {
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            st.after_frame(&mut self.ui, ui.ctx(), ms);
        }
    }
}

fn run_window(
    sink: Box<dyn OpSink>,
    rt: tokio::runtime::Handle,
    snapshot: Snapshot,
    rx: tokio::sync::mpsc::UnboundedReceiver<Event>,
    opts: GuiOptions,
    self_test: Option<SelfTest>,
) -> anyhow::Result<GuiExit> {
    let exit = Arc::new(Mutex::new(GuiExit::Closed));
    let exit_out = exit.clone();
    let title = format!("LOW · {}", snapshot.model);
    eframe::run_native(
        "LOW",
        native_options(&title),
        Box::new(move |cc| {
            let inbox = pump(&rt, cc.egui_ctx.clone(), rx);
            Ok(Box::new(Window {
                ui: SessionUi::new(&snapshot, sink, opts),
                inbox,
                exit,
                self_test,
            }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("cannot open the window: {e}"))?;
    let result = *exit_out.lock().unwrap();
    Ok(result)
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
    run_window(Box::new(handle), rt, snapshot, rx, opts, None)
}

/// A small window that shows a message, for errors before any session exists.
fn show_message(title: &str, text: String) -> anyhow::Result<()> {
    let title = title.to_string();
    eframe::run_ui_native(&title.clone(), native_options(&title), move |ui, _frame| {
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
    })
    .map_err(|e| anyhow::anyhow!("cannot open the window: {e}"))
}

fn ui_options(paths: &Paths, cfg: &config::Config, can_switch_to_tui: bool) -> GuiOptions {
    let prefs_file = paths.state.join("ui.toml");
    let prefs = low_view::UiPrefs::load(&prefs_file);
    let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = low_view::theme::load(&paths.themes_dir(), &name)
        .unwrap_or_else(|_| low_view::theme::low_dark());
    GuiOptions {
        theme,
        themes_dir: paths.themes_dir(),
        prefs,
        prefs_file,
        auto_allowed: false,
        can_switch_to_tui,
    }
}

const SELF_TEST_REPLY: &str = "## What LOW draws\n\nA reply with **bold**, *italic*, `code` and a list:\n\n- one\n- two\n  - nested\n\n```rust\nfn main() {\n    println!(\"hello from the self-test\");\n}\n```\n\n> A quote, to finish.";

/// `low-app --self-test`: a scripted session in a real window, then one line of JSON with
/// start-up time, memory, frame times and whether the idle window kept repainting.
fn self_test(rt: &tokio::runtime::Runtime, process_start: Instant) -> anyhow::Result<ExitCode> {
    let home = std::env::temp_dir().join(format!("low-app-self-test-{}", std::process::id()));
    let project = home.join("project");
    std::fs::create_dir_all(&project)?;
    let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
    let cfg = config::Config::default();
    let mock = low_providers::mock::MockProvider::new([low_providers::mock::MockReply::text(
        SELF_TEST_REPLY,
    )]);
    let target = Target {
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
    };
    let ec = wiring::engine_config(&SessionOptions::new(project), &cfg, &paths, &target, None)?;
    let handle = {
        let _guard = rt.enter();
        engine::spawn(ec)
    };
    let (snapshot, rx) = rt.block_on(handle.attach()).context("the engine stopped")?;
    let report = Arc::new(Mutex::new(None));
    let st = SelfTest {
        process_start,
        renderer: renderer().1,
        first_frame_ms: None,
        frames: 0,
        frame_ms: Vec::new(),
        stage: Stage::Start,
        idle_frames: 0,
        input_frames: 0,
        idle_causes: Default::default(),
        report: report.clone(),
    };
    let opts = ui_options(&paths, &cfg, false);
    let result = run_window(
        Box::new(handle.clone()),
        rt.handle().clone(),
        snapshot,
        rx,
        opts,
        Some(st),
    );
    handle.send(Op::Shutdown);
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

  FOLDER              project folder to open (default: the current folder)
  -m, --model MODEL   provider/model to use (default: default_model in config.toml)
      --self-test     open a scripted session, print timings and memory as JSON, exit
  -V, --version       print the version
  -h, --help          print this help

LOW_RENDERER=glow|wgpu picks the renderer.";

/// The `low-app` program.
pub fn main(args: Vec<String>, process_start: Instant) -> anyhow::Result<ExitCode> {
    let mut model = None;
    let mut folder: Option<PathBuf> = None;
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
            "-m" | "--model" => model = Some(it.next().context("--model needs a value")?),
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
    // Started from the Dock or a file manager, the current folder is `/`.
    let cwd = match folder {
        Some(f) => {
            std::fs::canonicalize(&f).with_context(|| format!("cannot open {}", f.display()))?
        }
        None => std::env::current_dir()
            .ok()
            .filter(|d| d.parent().is_some())
            .or_else(std::env::home_dir)
            .context("no folder to work in")?,
    };
    let request = ModelRequest {
        model,
        ..Default::default()
    };
    let target = match rt.block_on(wiring::resolve(&request, &cfg, &paths, &|_| {})) {
        Ok(t) => t,
        Err(e) => {
            show_message(
                "LOW needs a model",
                format!(
                    "{e:#}\n\nSet one up in a terminal with `low setup`. In-app setup is coming in the next version."
                ),
            )?;
            return Ok(ExitCode::from(1));
        }
    };
    let owned = target.owned_server.clone();
    let ec = wiring::engine_config(&SessionOptions::new(cwd), &cfg, &paths, &target, None)?;
    let handle = {
        let _guard = rt.enter();
        engine::spawn(ec)
    };
    let (snapshot, rx) = rt.block_on(handle.attach()).context("the engine stopped")?;
    let opts = ui_options(&paths, &cfg, false);
    let result = run_window(
        Box::new(handle.clone()),
        rt.handle().clone(),
        snapshot,
        rx,
        opts,
        None,
    );
    handle.send(Op::Shutdown);
    if let Some(id) = owned {
        let _ = rt.block_on(low_core::local::manager(&paths).stop(&id));
    }
    result.map(|_| ExitCode::SUCCESS)
}
