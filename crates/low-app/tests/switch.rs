//! Switching between saved sessions (the chat history), measured headless against a real
//! host: from `SelectSession` to the frame that first draws the chosen session's
//! transcript, and how long each frame takes from there. Sessions of three sizes are
//! saved in the test's LOW_HOME; `LOW_SWITCH_SESSIONS` may name a folder of session logs
//! (`*.jsonl`) to measure too, copied into it, never read in place.
//!
//! It means something only in optimised code on a quiet machine, so it is ignored:
//!
//! ```text
//! cargo test -p low-app --no-default-features --profile perf --test switch -- --ignored --nocapture
//! ```

use egui::vec2;
use egui_kittest::Harness;
use low_app::setup::Setup;
use low_app::{Shell, ShellOptions, ShellParts};
use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_core::models::Machine;
use low_core::secrets::Keys;
use low_core::wiring::{ModelRequest, Target};
use low_types::{ProjectId, SessionId};
use low_view::app::{AppAction, AppModel, SavedState, UiAction};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The slowest a switch to the biggest saved session may take, from the action to the frame
/// that draws its transcript, in optimised code (`low_view::selftest::SWITCH_MAX_MS`).
const SWITCH_BUDGET: Duration = Duration::from_millis(low_view::selftest::SWITCH_MAX_MS as u64);

struct Env {
    home: PathBuf,
    host: Host,
    rt: tokio::runtime::Runtime,
    project: ProjectId,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.rt.block_on(self.host.shutdown());
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn machine() -> Machine {
    Machine {
        free_mib: 8_000,
        about: "a test machine".into(),
    }
}

/// A saved session: `turns` turns, each a question, four rounds of a note and three tool
/// calls with their results (the first with reasoning and markdown), and an answer.
fn session_log(id: &str, cwd: &Path, turns: usize) -> String {
    let mut lines: Vec<Value> = vec![
        json!({"t": "session", "v": 1, "id": id, "cwd": cwd, "created": "2026-01-01 00:00",
               "model": "mock/self-test", "low": "0.1.0"}),
        json!({"t": "title", "title": format!("Switch {turns}")}),
    ];
    let mut item = 0u64;
    let mut next = || {
        item += 1;
        item
    };
    let code = |n: usize, lines: usize| -> String {
        (0..lines)
            .map(|i| match i % 4 {
                0 => format!("// Step {i} of part {n}: read what comes next."),
                1 => format!("fn read_{n}_{i}(input: &str) -> Option<i64> {{"),
                2 => "    input.trim().parse().ok()".to_string(),
                _ => "}".to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let prose = |n: usize, words: usize| -> String {
        let v = [
            "the", "parser", "reads", "each", "token", "and", "keeps", "its", "place",
        ];
        (0..words)
            .map(|i| v[(i * 7 + n) % v.len()])
            .collect::<Vec<_>>()
            .join(" ")
            + "."
    };
    let msg = |id: u64, turn: usize, origin: &str, role: &str, content: Value| {
        json!({"t": "item", "item": {"id": id, "epoch": 0, "turn": turn, "origin": origin,
            "message": {"role": role, "content": content}, "tokens": {"n": 400, "exact": false}}})
    };
    for turn in 1..=turns {
        lines.push(msg(
            next(),
            turn,
            "user",
            "user",
            json!([{"type": "text", "text": format!("Question {turn}: how is part {turn} read?")}]),
        ));
        for round in 0..4 {
            let answer = next();
            let calls: Vec<(String, &str, Value, String)> = vec![
                (
                    format!("c{turn}_{round}_0"),
                    "read",
                    json!({"path": format!("src/part_{turn}_{round}.rs")}),
                    code(turn + round, 60),
                ),
                (
                    format!("c{turn}_{round}_1"),
                    "bash",
                    json!({"command": format!("cargo test part_{turn}_{round}")}),
                    (0..40)
                        .map(|i| format!("test case_{i} ... ok"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                (
                    format!("c{turn}_{round}_2"),
                    "grep",
                    json!({"pattern": format!("fn read_{turn}"), "path": "src"}),
                    (0..12)
                        .map(|i| format!("src/part_{turn}.rs:{i}: fn read"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            ];
            let mut content = vec![];
            if round == 0 {
                content.push(json!({"type": "thinking", "text": prose(turn, 60)}));
                let md = format!(
                    "## Part {turn}\n\n{}\n\n- one\n- two\n  - nested\n\n| a | b |\n| --- | --- |\n| `1` | 2 |\n\n```rust\n{}\n```\n\n{}",
                    prose(turn, 90),
                    code(turn, 30),
                    prose(turn + 3, 80)
                );
                content.push(json!({"type": "text", "text": md}));
            } else {
                content.push(json!({"type": "text", "text": prose(turn + round, 18)}));
            }
            for (id, name, input, _) in &calls {
                content.push(json!({"type": "tool_use", "id": id, "name": name, "input": input}));
            }
            lines.push(msg(
                answer,
                turn,
                "assistant",
                "assistant",
                Value::Array(content),
            ));
            for (id, name, _, _) in &calls {
                lines.push(json!({"t": "tool", "item": answer, "call": id, "summary": {
                    "ok": true, "title": format!("{name} part {turn}"), "detail": "60 lines",
                    "tokens": 400, "elapsed_ms": 120}}));
            }
            let results: Vec<Value> = calls
                .iter()
                .map(|(id, _, _, out)| {
                    json!({"type": "tool_result", "tool_use_id": id,
                           "content": [{"type": "text", "text": out}], "is_error": false})
                })
                .collect();
            lines.push(msg(
                next(),
                turn,
                "tool_results",
                "user",
                Value::Array(results),
            ));
        }
        lines.push(msg(
            next(),
            turn,
            "assistant",
            "assistant",
            json!([{"type": "text", "text": format!("Done:\n\n```swift\n{}\n```\n\n{}", code(turn, 24), prose(turn, 60))}]),
        ));
        lines.push(
            json!({"t": "turn", "stats": {"usage": {"input": 4000, "cache_read": 3000,
            "cache_write": 0, "output": 600}, "read_ms": 100.0, "gen_ms": 900.0,
            "wall_ms": 1500, "tool_ms": 240, "requests": 2}}),
        );
    }
    lines.iter().map(|l| l.to_string() + "\n").collect()
}

/// A host on a temporary LOW_HOME whose project holds the saved sessions, and the shell on
/// it. Returns the sessions, smallest first, with their names and sizes.
fn start() -> (
    Env,
    Harness<'static, Shell>,
    Vec<(SessionId, String, usize)>,
) {
    let home = std::env::temp_dir().join(format!("low-app-switch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let project_dir = home.join("project");
    std::fs::create_dir_all(&project_dir).unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    low_core::config::edit::set_string(&paths, None, "default_model", "mock/self-test").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    // The self-test's scripted model: resuming a session asks it nothing.
    let url = rt.block_on(low_app::selftest::serve()).unwrap();
    let mut hc = HostConfig::new(paths.clone());
    hc.targets = Some(Arc::new(move |_req: &ModelRequest| {
        Ok::<Target, anyhow::Error>(low_app::selftest::target(&url))
    }));
    hc.machine = Some(machine());
    let (host, events) = {
        let _g = rt.enter();
        Host::start(hc)
    };
    let project = host.add_project(&project_dir).unwrap();
    let dir = paths
        .sessions_dir()
        .join(low_core::engine::project_key(&project.path));
    std::fs::create_dir_all(&dir).unwrap();
    let mut saved = Vec::new();
    for (n, (name, turns)) in [("small", 2), ("medium", 12), ("big", 40)]
        .into_iter()
        .enumerate()
    {
        let id = format!("20260101-000{n}-switch");
        let log = session_log(&id, &project.path, turns);
        std::fs::write(dir.join(format!("{id}.jsonl")), &log).unwrap();
        saved.push((SessionId(id), name.to_string(), log.len()));
    }
    if let Some(extra) = std::env::var_os("LOW_SWITCH_SESSIONS").filter(|v| !v.is_empty()) {
        for entry in std::fs::read_dir(extra).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                let data = std::fs::read(&path).unwrap();
                let id = path.file_stem().unwrap().to_string_lossy().to_string();
                std::fs::write(dir.join(path.file_name().unwrap()), &data).unwrap();
                saved.push((SessionId(id.clone()), id, data.len()));
            }
        }
        saved.sort_by_key(|s| s.2);
    }
    let keys = Keys::with_store(&paths, None).with_env(|_| None);
    let shell = Shell::new(
        AppModel::new(true),
        &SavedState::default(),
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            setup: Arc::new(Setup::new(paths.clone(), keys).with_machine(machine())),
            picker: Arc::new(low_app::effects::NoPicker),
            options: ShellOptions {
                theme: low_view::theme::low_dark(),
                themes_dir: home.join("themes"),
                prefs: Default::default(),
                prefs_file: home.join("ui.toml"),
                auto_allowed: false,
                intro: false,
            },
            state_file: None,
        },
    );
    let harness = Harness::builder()
        .with_size(vec2(1470.0, 840.0))
        .with_max_steps(60)
        .build_ui_state(|ui, shell: &mut Shell| shell.show(ui), shell);
    // Saved chats may hold characters the test's one font cannot draw.
    harness
        .ctx
        .set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
    let env = Env {
        home,
        host,
        rt,
        project: project.id,
    };
    (env, harness, saved)
}

/// One switch: when its transcript was first drawn, that frame's time, and the slowest
/// of the frames after it.
struct Switch {
    shown: Duration,
    first_frame: Duration,
    later_max: Duration,
}

fn switch(env: &Env, h: &mut Harness<'static, Shell>, id: &SessionId) -> Switch {
    let start = Instant::now();
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::SelectSession {
            project: env.project.clone(),
            id: id.clone(),
        }));
    let (shown, first_frame) = loop {
        // Whether the session's transcript is in hand before this frame draws it.
        let ready = h.state().model().active.as_ref() == Some(id)
            && h.state_mut()
                .view(id)
                .is_some_and(|v| !v.state.cells.is_empty());
        let t = Instant::now();
        h.step();
        let took = t.elapsed();
        if ready {
            break (start.elapsed(), took);
        }
        if start.elapsed() > Duration::from_secs(10) {
            let active = h.state().model().active.clone();
            let view = h.state_mut().view(id).map(|v| v.state.cells.len());
            panic!(
                "{} never showed: active {active:?}, cells {view:?}, toasts {:?}",
                id.0,
                h.state().model().toasts
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let mut later_max = Duration::ZERO;
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(5));
        let t = Instant::now();
        h.step();
        later_max = later_max.max(t.elapsed());
    }
    Switch {
        shown,
        first_frame,
        later_max,
    }
}

#[test]
#[ignore = "a timing: run in the perf profile on a quiet machine"]
fn switching_sessions_draws_the_chosen_one_quickly() {
    let (env, mut h, saved) = start();
    for _ in 0..30 {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let mut biggest = Duration::ZERO;
    for round in ["cold", "warm"] {
        for (id, name, bytes) in &saved {
            let s = switch(&env, &mut h, id);
            println!(
                "switch {name} {round} {} KB: shown {:.1} ms, its frame {:.1} ms, later frames at most {:.1} ms",
                bytes / 1024,
                ms(s.shown),
                ms(s.first_frame),
                ms(s.later_max)
            );
            if name == "big" {
                biggest = biggest.max(s.shown);
            }
        }
    }
    assert!(
        biggest <= SWITCH_BUDGET,
        "a switch to the biggest session took {:.0} ms (at most {:.0})",
        ms(biggest),
        ms(SWITCH_BUDGET)
    );
}
