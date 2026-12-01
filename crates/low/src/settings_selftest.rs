//! `low settings --self-test` (hidden, plan-tui-settings 5.6 and 5.8): every page of the
//! settings area drawn at four sizes against a host in a temporary folder, and a JSON
//! report: the pages, the frames, the slowest draw, the slowest key, the first open,
//! panics (none) and pages still busy once read (none: the run loop would draw while
//! idle). The host has a fixed machine, so no llama-server is asked for its devices, and
//! its Hugging Face and releases addresses are closed ports on this computer.

use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_tui::settings::frame_text;
use low_tui::{Chrome, KeyCode, KeyEvent, KeyModifiers, Palette, Screen, Target};
use low_view::app::AppAction;
use low_view::app::terminal::{NAV, Page};
use serde_json::json;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The sizes every page is drawn at (plan-tui-settings 6).
const SIZES: [(u16, u16); 4] = [(120, 40), (80, 24), (60, 20), (40, 10)];
/// How long a page may take to read everything it shows.
const SETTLE: Duration = Duration::from_secs(5);

/// A closed port: what is asked there fails at once, on this computer.
const NOWHERE: &str = "http://127.0.0.1:9";

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1000.0 * 100.0).round() / 100.0
}

/// Feed the screen what the host sends until it has nothing more and is not busy.
fn settle(
    rt: &tokio::runtime::Runtime,
    screen: &mut Screen,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppAction>,
    host: &low_fx::Executor,
) {
    let since = Instant::now();
    while since.elapsed() < SETTLE {
        match rt.block_on(tokio::time::timeout(Duration::from_millis(150), rx.recv())) {
            Ok(Some(a)) => {
                screen.on_app(a, host);
            }
            Ok(None) => break,
            Err(_) if !screen.busy() => break,
            Err(_) => {}
        }
    }
}

pub fn run(rt: &tokio::runtime::Runtime) -> anyhow::Result<ExitCode> {
    let home = std::env::temp_dir().join(format!("low-settings-self-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home)?;
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let _rt = rt.enter();
    let mut hc = HostConfig::new(paths.clone());
    hc.program = None;
    hc.machine = Some(low_core::models::Machine {
        free_mib: 8192,
        about: "self-test".into(),
    });
    hc.hub = Some(low_local::hf::Hub::new(NOWHERE, None));
    hc.update_api = Some(NOWHERE.into());
    let (host, events) = Host::start(hc);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let fx = low_fx::Executor::new(host.clone(), rt.handle().clone(), move |a| {
        let _ = tx.send(a);
    });
    fx.forward(events);
    let keymap = low_view::keymap::Keymap::from_config(
        low_view::keymap::Platform::current(),
        &Default::default(),
    )
    .0;
    let pal = Palette::new(low_view::theme::low_dark());
    let chrome = Chrome::default();

    let opened = Instant::now();
    let mut screen = Screen::new(keymap, None);
    screen.set_cwd(Some(home.clone()));
    let mut first_open = None;
    let (mut frames, mut slowest, mut slowest_at) = (0usize, Duration::ZERO, String::new());
    let (mut slowest_key, mut slowest_key_at) = (Duration::ZERO, String::new());
    let mut panics: Vec<String> = Vec::new();
    let mut busy: Vec<&str> = Vec::new();
    let mut short: Vec<String> = Vec::new();
    for &page in NAV {
        let name = page.slug();
        if catch_unwind(AssertUnwindSafe(|| screen.open(Target::Page(page), &fx))).is_err() {
            panics.push(format!("{name}: open"));
            continue;
        }
        settle(rt, &mut screen, &mut rx, &fx);
        first_open.get_or_insert(opened.elapsed());
        if screen.busy() {
            busy.push(name);
        }
        for (w, h) in SIZES {
            let at = Instant::now();
            match catch_unwind(AssertUnwindSafe(|| {
                frame_text(&mut screen, w, h, &pal, &chrome)
            })) {
                Ok(text) => {
                    let took = at.elapsed();
                    frames += 1;
                    if took > slowest {
                        (slowest, slowest_at) = (took, format!("{name} {w}x{h}"));
                    }
                    if text.lines().count() != usize::from(h) {
                        short.push(format!("{name} {w}x{h}"));
                    }
                }
                Err(_) => panics.push(format!("{name} {w}x{h}")),
            }
        }
        // A key to the next frame, at the largest size.
        let at = Instant::now();
        let keyed = catch_unwind(AssertUnwindSafe(|| {
            screen.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE), &fx);
            frame_text(&mut screen, 120, 40, &pal, &chrome)
        }));
        match keyed {
            Ok(_) if at.elapsed() > slowest_key => {
                (slowest_key, slowest_key_at) = (at.elapsed(), name.to_string());
            }
            Ok(_) => {}
            Err(_) => panics.push(format!("{name}: a key")),
        }
        // Whatever the key started.
        settle(rt, &mut screen, &mut rx, &fx);
    }
    rt.block_on(host.shutdown());
    let _ = std::fs::remove_dir_all(&home);

    let pages: Vec<&str> = NAV.iter().map(|p: &Page| p.slug()).collect();
    let ok = panics.is_empty() && busy.is_empty() && short.is_empty();
    let report = json!({
        "ok": ok,
        "pages": pages.len(),
        "names": pages,
        "frames": frames,
        "sizes": SIZES.iter().map(|(w, h)| format!("{w}x{h}")).collect::<Vec<_>>(),
        "first_open_ms": first_open.map(ms),
        "slowest_draw_ms": ms(slowest),
        "slowest_draw": slowest_at,
        "slowest_key_ms": ms(slowest_key),
        "slowest_key": slowest_key_at,
        "panics": panics,
        "busy_when_read": busy,
        "frames_not_filled": short,
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}
