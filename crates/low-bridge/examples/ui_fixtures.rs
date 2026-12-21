//! Write the six mockup screens of `low_view::fixtures` in bridge form, for the macOS app
//! to replay: `tests/fixtures/ui/screens/<screen>.jsonl`, lines as in
//! `tests/fixtures/bridge/` (`{"dir":"c2h"|"h2c","msg":{...}}`).
//!
//!     cargo run -p low-bridge --features fixtures --example ui_fixtures
//!     cargo run -p low-bridge --features fixtures --example ui_fixtures -- --check
//!
//! `--check` writes nothing and fails when a file differs from what it would write, so a
//! test (`tests/ui_fixtures.rs`) keeps the files equal to the generator. `--out DIR` writes
//! elsewhere.
//!
//! Each screen starts with `hello` (the answer of `tests/fixtures/bridge/hello.jsonl`, with
//! the fixtures' default model, or one without config for onboarding). Then, except on
//! onboarding: the projects and their saved sessions with their states; the local models
//! (`models.overview`, `models.list`, the server's and the queue's `app.event`s, and
//! `jobs.list` with the paused download). Then what the screen adds:
//!
//! - workspace, terminal, palette: the session on screen, opened and attached: its
//!   `session.attach` answer is `low_view::fixtures::session()` in wire form, as the host's
//!   session view writes it (assistant markdown as blocks, code as one plain span, no
//!   syntax classes: the outlines do not read them), and the `session.diff` of the first
//!   changed file, which the Changes tab opens on. Terminal adds `term.open` (a frame with
//!   the session's header row only).
//! - settings-providers: `settings.get` and `keys.status`.
//! - search (`search.jsonl`, not a mockup screen): the workspace screen with
//!   `low_view::fixtures::search_session()` attached instead, a turn that searched the
//!   web, for the captures of the search step.
//! - live-search (`live-search.jsonl`, not a mockup screen): the same with
//!   `low_view::fixtures::live_search_session()`, the turn still running its second search,
//!   for the captures of a live search row.
//! - agents (`agents.jsonl`, `Screen::Agents`, paused until its outline is proved): the
//!   workspace screen with the session's sub-agents (`agents` in its attach answer, each
//!   with its `task` cell), then `session.agent` of each one that has steps, as the host
//!   answers it while they run.
//! - attach (`attach.jsonl`, `Screen::Attach`, paused until its outline is proved): the
//!   workspace screen with `low_view::fixtures::attach_session()` attached, a message with
//!   two images and a PDF, then the tray the app stages and plans: `attach.stage` of a
//!   pasted image and a long PDF, and `attach.plan` of both (`fixtures::attach_tray`).
//!
//! What the user does on a screen is not a message, and each app does it itself after the
//! replay: open the inspector on Changes (all three session screens), switch to the
//! terminal view (terminal), open the palette (palette), go to the model manager's
//! Installed view (models), open Settings on Providers (settings-providers). The window
//! size is `Screen::size`.

use low_bridge::wire::{
    self, AgentDetail, AgentView, Block, BlockKind, Cell, CellKind, ChangedFile, DiffKind,
    DiffLine, PendingView, ProjectList, SessionList, SessionRow, SessionState, Span, Status,
};
use low_types::{AppEvent, Pending, SessionId, SessionStatus};
use low_view::fixtures::{self, Screen};
use low_view::markdown::{self as md, MdBlock};
use low_view::state::{self as vs, AppState};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The `hello` answer the bridge fixtures record.
fn hello(has_config: bool) -> Value {
    let text = std::fs::read_to_string(root().join("tests/fixtures/bridge/hello.jsonl"))
        .expect("tests/fixtures/bridge/hello.jsonl");
    let mut result = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|l| l["dir"] == "h2c" && l["msg"]["id"] == 1)
        .map(|l| l["msg"]["result"].clone())
        .expect("hello's answer");
    result["has_config"] = json!(has_config);
    if let Some(o) = result.as_object_mut() {
        if has_config {
            o.insert("default_model".into(), json!(fixtures::DEFAULT_MODEL));
        } else {
            o.remove("default_model");
        }
    }
    result
}

/// The session's start, as the host's `phase_since_ms` gives it.
const PHASE_SINCE_MS: i64 = (fixtures::NOW - 42) * 1000;

fn span(s: &md::Span) -> Span {
    let st = s.style;
    let mut bits = 0;
    for (on, bit) in [
        (st.bold, wire::style::BOLD),
        (st.italic, wire::style::ITALIC),
        (st.code, wire::style::CODE),
        (st.link, wire::style::LINK),
        (st.strike, wire::style::STRIKE),
    ] {
        if on {
            bits |= bit;
        }
    }
    // A reference (`#6.3`, `#1.f3:p3`) as the host's `md` writes it: the REF bit, its link.
    let reference = s.reference.as_ref();
    if reference.is_some() {
        bits |= wire::style::REF;
    }
    Span {
        t: s.text.clone(),
        s: bits,
        c: None,
        href: reference.map(md::Ref::href).or_else(|| s.href.clone()),
    }
}

/// `low_view` markdown as wire blocks (as the host's `md` module writes them, without
/// syntax classes).
fn block(b: &MdBlock) -> Block {
    let inline = |kind| Block {
        kind,
        spans: b.spans.iter().map(span).collect(),
    };
    match &b.kind {
        md::BlockKind::Paragraph => inline(BlockKind::Paragraph),
        md::BlockKind::Heading(level) => inline(BlockKind::Heading { level: *level }),
        md::BlockKind::Quote => inline(BlockKind::Quote),
        md::BlockKind::Item { depth, marker } => inline(BlockKind::Item {
            depth: *depth,
            marker: marker.clone(),
        }),
        md::BlockKind::Code { lang } => {
            let code: Vec<&str> = b.spans.iter().map(|s| s.text.as_str()).collect();
            Block {
                kind: BlockKind::Code { lang: lang.clone() },
                spans: vec![Span {
                    t: code.join("\n"),
                    ..Default::default()
                }],
            }
        }
        md::BlockKind::Rule => Block {
            kind: BlockKind::Rule,
            spans: Vec::new(),
        },
        md::BlockKind::TableRow { header, .. } => Block {
            kind: BlockKind::Row {
                header: *header,
                cells: b
                    .cells
                    .iter()
                    .map(|c| c.iter().map(span).collect())
                    .collect(),
            },
            spans: Vec::new(),
        },
    }
}

fn cell(index: usize, c: &vs::Cell) -> Cell {
    let (kind, level) = match c.kind {
        vs::CellKind::User => (CellKind::User, None),
        vs::CellKind::Assistant => (CellKind::Assistant, None),
        vs::CellKind::Thinking => (CellKind::Thinking, None),
        vs::CellKind::Note => (CellKind::Note, None),
        vs::CellKind::Tool => (CellKind::Tool, None),
        vs::CellKind::Notice(l) => (CellKind::Notice, Some(l)),
        vs::CellKind::Report => (CellKind::Report, None),
        vs::CellKind::Divider => (CellKind::Divider, None),
    };
    let assistant = kind == CellKind::Assistant;
    Cell {
        search: c.search.clone().map(Box::new),
        sources: c.sources.clone().into_boxed_slice(),
        // `#1`, `#1.2`: as the host's session view writes them (`state.rs` handles).
        handle: c.handle.map(|h| h.to_string()),
        images: c.images,
        steered: c.steered,
        index: index as u32,
        version: index as u64 + 1,
        kind,
        level,
        title: c.title.clone(),
        text: if assistant {
            String::new()
        } else {
            c.text.clone()
        },
        text_len: c.text.len() as u32,
        blocks: if assistant {
            c.md().iter().map(block).collect()
        } else {
            Vec::new()
        },
        streaming: c.streaming,
        item: c.item,
        summary: c.summary.clone(),
        elapsed_ms: c.elapsed_ms,
        attachments: c.attachments.clone(),
        lines: None,
        label: c.label.clone(),
        files: c.files.clone().into_boxed_slice(),
        process: c.process.clone(),
        call: (kind == CellKind::Tool).then(|| c.call.clone()).flatten(),
        outside_sandbox: false,
    }
}

/// A unified diff's hunks as wire lines, numbered from their headers.
fn diff_lines(unified: &str) -> Vec<DiffLine> {
    let (mut o, mut n) = (0u32, 0u32);
    let mut out = Vec::new();
    let line = |k, t: &str, o, n| DiffLine {
        c: None,
        k,
        t: t.to_string(),
        o,
        n,
    };
    for l in unified.lines() {
        if let Some(rest) = l.strip_prefix("@@ ") {
            let start = |p: &str| {
                p[1..]
                    .split(',')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0)
            };
            let mut parts = rest.split_whitespace();
            o = parts.next().map_or(0, start);
            n = parts.next().map_or(0, start);
            out.push(line(DiffKind::Hunk, l, None, None));
        } else if l.starts_with("--- ") || l.starts_with("+++ ") {
            out.push(line(DiffKind::Meta, l, None, None));
        } else if let Some(t) = l.strip_prefix('-') {
            out.push(line(DiffKind::Del, t, Some(o), None));
            o += 1;
        } else if let Some(t) = l.strip_prefix('+') {
            out.push(line(DiffKind::Add, t, None, Some(n)));
            n += 1;
        } else {
            out.push(line(
                DiffKind::Ctx,
                l.get(1..).unwrap_or(""),
                Some(o),
                Some(n),
            ));
            o += 1;
            n += 1;
        }
    }
    out
}

fn pending(p: &Pending) -> PendingView {
    match p {
        Pending::Approval(r) => PendingView::Approval {
            // A sub-agent's request carries its parent's `task` call.
            call: r.agent.as_ref().map(|_| r.call.id.clone()),
            id: r.id,
            title: r.title.clone(),
            label: r.label.clone(),
            kind: r.kind,
            preview_kind: r.preview_kind,
            // As the host sends it: a diff's lines, else each line as context.
            preview: match (r.preview.as_deref(), r.preview_kind) {
                (None, _) => Vec::new(),
                (Some(diff), low_types::PreviewKind::Diff) => diff_lines(diff),
                (Some(text), _) => text
                    .lines()
                    .map(|l| DiffLine {
                        c: None,
                        k: DiffKind::Ctx,
                        t: l.to_string(),
                        o: None,
                        n: None,
                    })
                    .collect(),
            },
            risk: r.risk.clone(),
            suggested_rule: r.suggested_rule.clone(),
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: r.agent.clone(),
        },
        Pending::Ask(a) => PendingView::Ask {
            id: a.id,
            question: a.question.clone(),
            options: a.options.clone(),
        },
    }
}

/// The session's state in wire form: the answer to `session.attach`.
fn attached(s: &AppState) -> SessionState {
    let (phase, phase_label) = match &s.phase {
        vs::Phase::Idle => (wire::Phase::Idle, None),
        vs::Phase::Reading => (wire::Phase::Reading, None),
        vs::Phase::Thinking => (wire::Phase::Thinking, None),
        vs::Phase::Writing => (wire::Phase::Writing, None),
        vs::Phase::Tool(t) => (wire::Phase::Tool, Some(t.clone())),
        vs::Phase::Waiting => (wire::Phase::Waiting, None),
    };
    SessionState {
        agents: s
            .agents
            .iter()
            .map(|e| AgentView {
                node: e.node.clone(),
                cell: e
                    .cell
                    .or_else(|| {
                        s.cells.iter().position(|c| {
                            c.kind == vs::CellKind::Tool && c.call.as_deref() == Some(&e.node.call)
                        })
                    })
                    .map(|i| i as u32),
            })
            .collect(),
        id: s.session.id.clone(),
        seq: 0,
        title: s.session.title.clone(),
        cwd: s.session.cwd.clone(),
        total_cells: s.cells.len() as u32,
        cells: s
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| cell(i, c))
            .collect(),
        status: Status {
            profile: None,
            vision: None,
            busy: s.busy,
            phase,
            phase_label,
            phase_since_ms: PHASE_SINCE_MS,
            reading: s.reading.clone(),
            mode: s.mode,
            model: s.model.clone(),
            reasoning: s.reasoning,
            reasoning_control: s.reasoning_control.clone(),
            meter: s.meter.clone(),
            stats: s.stats.clone(),
            last_turn: s.last_turn.clone(),
            server: None,
            loading: None,
            compacting: false,
            problem: s.problem.clone(),
            auto_allowed: s.auto_allowed,
            modes: Vec::new(),
            billing: None,
            price: None,
            pdf: s.inputs.as_ref().map(|i| i.pdf),
            inputs: s.inputs.clone().map(Box::new),
            agents_off: s.agents_off,
            processes: s.running_processes() as u32,
            sandbox: s.sandbox.clone(),
        },
        pending: s.pending.iter().map(pending).collect(),
        todos: s.todos.clone(),
        changes: s
            .changes
            .iter()
            .map(|c| ChangedFile {
                path: c.path.clone(),
                created: c.created,
                added: c.added,
                removed: c.removed,
                edits: c.edits,
                hunks: c.hunks,
                deleted: c.deleted,
                binary: c.binary,
                commands: c.commands,
                unkept: c.unkept,
            })
            .collect(),
        pins: s.pins.clone(),
        queued: s.queued.clone(),
        commands: Vec::new(),
        processes: Vec::new(),
    }
}

/// The terminal view's first frame: the session's header row.
fn term_frame(id: &str) -> Value {
    json!({
        "id": id, "seq": 1, "cols": 80, "rows": 24, "cursor": [2, 21], "full": true,
        "lines": [{"y": 0, "runs": [
            {"x": 1, "t": "\u{282d}\u{282d}\u{282d}\u{2824}\u{2824}"},
            {"x": 6, "t": "\u{25e6}", "fg": "#9c9cb0"},
            {"x": 8, "t": "low", "a": 1},
            {"x": 13, "t": fixtures::DEFAULT_MODEL},
            {"x": 34, "t": "\u{b7} ~/code/api-server \u{b7} effort medium", "fg": "#9c9cb0"},
            {"x": 75, "t": " ask ", "fg": "#9c9cb0", "a": 16}
        ]}]
    })
}

fn value<T: serde::Serialize>(t: &T) -> Value {
    serde_json::to_value(t).expect("serialisable")
}

/// What `screen` holds, in bridge form.
/// The workspace screen with the search step's session on it
/// (`low_view::fixtures::search_session`): `screens/search.jsonl`, for the captures of a
/// web search in both apps.
pub const SEARCH: &str = "search";

/// The workspace screen with a search still running
/// (`low_view::fixtures::live_search_session`): `screens/live-search.jsonl`.
pub const LIVE_SEARCH: &str = "live-search";

fn lines(screen: Screen) -> Vec<Value> {
    lines_of(screen, None)
}

fn lines_of(screen: Screen, session: Option<AppState>) -> Vec<Value> {
    let mut state = fixtures::screen(screen);
    if let Some(s) = session {
        state.session = Some(s);
    }
    let m = &state.model;
    let mut out = Vec::new();
    let mut id = 0u64;
    let mut ask = |out: &mut Vec<Value>, method: &str, params: Value, result: Value| {
        id += 1;
        out.push(json!({"dir": "c2h", "msg": {"id": id, "method": method, "params": params}}));
        out.push(json!({"dir": "h2c", "msg": {"id": id, "result": result}}));
    };
    let event = |out: &mut Vec<Value>, e: AppEvent| {
        out.push(json!({"dir": "h2c", "msg": {"method": "app.event", "params": value(&e)}}));
    };
    let has_config = m.has_model;
    let hello_params = json!({"protocol": 1, "client": {"name": "LOW.app", "version": "0.1.0"}});
    ask(&mut out, "hello", hello_params, hello(has_config));
    if screen != Screen::Onboarding {
        let projects = ProjectList {
            projects: m.projects.clone(),
        };
        ask(&mut out, "projects.list", json!({}), value(&projects));
        for p in &m.projects {
            let list = SessionList {
                sessions: m
                    .sessions
                    .get(&p.id)
                    .into_iter()
                    .flatten()
                    .map(|meta| SessionRow {
                        meta: meta.clone(),
                        status: m
                            .statuses
                            .get(&meta.id)
                            .copied()
                            .unwrap_or(SessionStatus::Idle),
                        detail: m.details.get(&meta.id).cloned(),
                    })
                    .collect(),
            };
            ask(
                &mut out,
                "sessions.list",
                json!({"project": p.id}),
                value(&list),
            );
        }
        ask(
            &mut out,
            "profiles.list",
            json!({}),
            json!({
                "profiles": low_core::profiles::builtin()
                    .into_iter()
                    .map(|p| p.info)
                    .collect::<Vec<_>>(),
                "default": low_core::profiles::DEFAULT,
            }),
        );
        ask(
            &mut out,
            "models.overview",
            json!({}),
            value(&fixtures::overview()),
        );
        ask(
            &mut out,
            "models.list",
            json!({}),
            json!({"models": fixtures::model_rows()}),
        );
        let (model, state) = fixtures::server_state();
        event(&mut out, AppEvent::Server { model, state });
        let (model, holder, waiting) = fixtures::queue();
        event(
            &mut out,
            AppEvent::Queue {
                model,
                holder,
                waiting,
            },
        );
        let d = fixtures::paused_download();
        let job = json!({
            "id": d.id, "spec": d.spec, "title": d.title, "state": "cancelled",
            "done": d.done, "total": d.total,
            "message": "Stopped. Starting it again resumes the download.",
            "started": d.updated - 300, "updated": d.updated
        });
        ask(&mut out, "jobs.list", json!({}), json!({"jobs": [job]}));
    }
    if let Some(session) = &state.session {
        let (project, sid) = (fixtures::API_SERVER, fixtures::ACTIVE);
        let opened = AppEvent::SessionOpened {
            id: SessionId(sid.into()),
            project: low_types::ProjectId(project.into()),
            model: fixtures::DEFAULT_MODEL.into(),
        };
        // `session_opened` comes before the answer, as the host sends it.
        let at = out.len() + 1;
        ask(
            &mut out,
            "session.open",
            json!({"resume": {"project": project, "id": sid}}),
            json!({"id": sid, "project": project, "model": fixtures::DEFAULT_MODEL}),
        );
        out.insert(
            at,
            json!({"dir": "h2c", "msg": {"method": "app.event", "params": value(&opened)}}),
        );
        ask(
            &mut out,
            "session.attach",
            json!({"id": sid, "window": 200}),
            value(&attached(session)),
        );
        // The Changes tab opens on its first file and asks for its diff.
        ask(
            &mut out,
            "session.diff",
            json!({"id": sid, "path": "src/lexer.rs"}),
            json!({"path": "src/lexer.rs", "lines": diff_lines(fixtures::LEXER_DIFF)}),
        );
        if screen == Screen::Agents {
            // The Agents tab asks for each sub-agent it shows with its steps.
            for e in session.agents.iter().filter(|e| !e.steps.is_empty()) {
                let detail = AgentDetail {
                    call: e.node.call.clone(),
                    prompt: e.prompt.clone(),
                    steps: e.steps.clone(),
                    earlier: 0,
                    missing: false,
                };
                ask(
                    &mut out,
                    "session.agent",
                    json!({"id": sid, "call": e.node.call}),
                    value(&detail),
                );
            }
        }
        if screen == Screen::Terminal {
            ask(
                &mut out,
                "term.open",
                json!({"id": sid, "cols": 80, "rows": 24}),
                term_frame(sid),
            );
        }
    }
    if screen == Screen::Attach {
        let tray = fixtures::attach_tray();
        let paths = [
            json!({"token": 1, "path": format!("{}/Library/Caches/low/paste/paste-20261127-0931.png", fixtures::HOME),
                   "name": "Pasted image", "temp": true}),
            json!({"token": 2, "path": format!("{}/Documents/manual.pdf", fixtures::HOME)}),
        ];
        let staged: Vec<Value> = tray
            .iter()
            .enumerate()
            .map(|(i, (f, _))| json!({"token": i + 1, "file": value(f)}))
            .collect();
        ask(
            &mut out,
            "attach.stage",
            json!({"files": paths}),
            json!({"files": staged}),
        );
        let sends: Vec<Value> = tray
            .iter()
            .map(|(f, _)| value(&low_types::FileSend::auto(f.blob.clone())))
            .collect();
        let plans: Vec<low_types::FilePlan> = tray.iter().map(|(_, p)| p.clone()).collect();
        let total = low_types::FileTotal {
            files: 2,
            tokens: plans.iter().map(|p| p.tokens).sum(),
            bytes: plans.iter().map(|p| p.bytes).sum(),
            secs: None,
            cost_usd: None,
            line: low_view::attach::choose_line("manual.pdf"),
            fits: false,
        };
        ask(
            &mut out,
            "attach.plan",
            json!({"id": fixtures::ACTIVE, "files": sends}),
            json!({"plans": value(&plans), "total": value(&total)}),
        );
    }
    if screen == Screen::SettingsProviders {
        let file = format!("{}/.config/low/config.toml", fixtures::HOME);
        ask(
            &mut out,
            "settings.get",
            json!({}),
            json!({"file": file, "exists": true, "config": fixtures::config()}),
        );
        let keys: Vec<Value> = fixtures::keys()
            .iter()
            .map(|k| {
                use low_view::app::settings::KeyFrom;
                let mut row = match &k.from {
                    KeyFrom::Keychain => json!({"provider": k.provider, "source": "keychain"}),
                    KeyFrom::File => json!({"provider": k.provider, "source": "file"}),
                    KeyFrom::Missing => json!({"provider": k.provider, "source": "missing"}),
                    KeyFrom::Env(var) => {
                        json!({"provider": k.provider, "source": "env", "env": var})
                    }
                };
                // The last key test (`provider_state`), as `keys.status` writes it.
                if let Some(c) = &k.checked {
                    let mut checked = json!({"at_ms": c.at_ms, "ok": c.ok});
                    if let Some(ms) = c.latency_ms {
                        checked["latency_ms"] = json!(ms);
                    }
                    row["checked"] = checked;
                }
                row
            })
            .collect();
        ask(&mut out, "keys.status", json!({}), json!({"keys": keys}));
    }
    if let Some(first) = out.first_mut() {
        first["note"] = json!(format!(
            "The {} mockup screen, from low_view::fixtures (written by the ui_fixtures example).",
            screen.name()
        ));
    }
    out
}

fn text(screen: Screen) -> String {
    text_of(lines(screen))
}

/// `screens/search.jsonl`: the workspace screen with the search step's session.
fn search_text() -> String {
    text_of(lines_of(
        Screen::Workspace,
        Some(fixtures::search_session()),
    ))
}

fn text_of(lines: Vec<Value>) -> String {
    let mut s = String::new();
    for l in lines {
        // `dir`, then `note`, then `msg`, as the bridge fixtures write them.
        let note = l
            .get("note")
            .map(|n| format!(",\"note\":{n}"))
            .unwrap_or_default();
        s.push_str(&format!(
            "{{\"dir\":{}{note},\"msg\":{}}}\n",
            l["dir"], l["msg"]
        ));
    }
    s
}

/// The files in `dir` that are not what the generator writes.
pub fn differences(dir: &Path) -> Vec<String> {
    files(dir)
        .into_iter()
        .filter(|(file, want)| std::fs::read_to_string(file).ok().as_deref() != Some(want))
        .map(|(file, _)| file.display().to_string())
        .collect()
}

/// Every file written, and what it holds.
fn files(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = Screen::ALL
        .into_iter()
        .map(|screen| dir.join(format!("{}.jsonl", screen.name())))
        .zip(Screen::ALL.map(text))
        .collect();
    out.push((dir.join(format!("{SEARCH}.jsonl")), search_text()));
    out.push((
        dir.join(format!("{LIVE_SEARCH}.jsonl")),
        text_of(lines_of(
            Screen::Workspace,
            Some(fixtures::live_search_session()),
        )),
    ));
    for screen in [Screen::Attach, Screen::Agents] {
        if !Screen::ALL.contains(&screen) {
            out.push((dir.join(format!("{}.jsonl", screen.name())), text(screen)));
        }
    }
    out
}

/// Where the files are kept.
pub fn screens_dir() -> PathBuf {
    root().join("tests/fixtures/ui/screens")
}

#[allow(dead_code)]
fn main() -> ExitCode {
    let mut check = false;
    let mut out = screens_dir();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--check" => check = true,
            "--out" => match args.next() {
                Some(d) => out = PathBuf::from(d),
                None => {
                    eprintln!("ui_fixtures: --out needs a folder");
                    return ExitCode::from(2);
                }
            },
            other => {
                eprintln!("ui_fixtures: unknown argument {other} (--check, --out DIR)");
                return ExitCode::from(2);
            }
        }
    }
    if !check {
        for (file, text) in files(&out) {
            let written = std::fs::create_dir_all(&out).and_then(|()| std::fs::write(&file, text));
            if let Err(e) = written {
                eprintln!("ui_fixtures: {}: {e}", file.display());
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    let differ = differences(&out);
    if !differ.is_empty() {
        eprintln!(
            "ui_fixtures: not what low_view::fixtures gives (run without --check to write):\n  {}",
            differ.join("\n  ")
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
