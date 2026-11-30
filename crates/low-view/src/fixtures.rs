//! The state of the six mockup screens (ui-spec.md 12.4), built once, here, for both apps:
//! the egui app's outline tests draw it, and `low-bridge`'s `ui_fixtures` example writes it
//! in bridge form (`tests/fixtures/ui/screens/<screen>.jsonl`) for the macOS app to replay.
//! Behind the `fixtures` feature.
//!
//! Each screen is what the host told the app, applied to an [`AppModel`] the way the apps
//! apply it: the projects and their sessions, each session's state, the local models
//! ([`overview`], [`model_rows`], the server and its queue, a paused download), and for
//! the session on screen ([`ACTIVE`]) its engine events ([`session_events`]) applied to an
//! [`AppState`]. The `ui_fixtures` example writes the same values as the host's answers
//! and notifications, so both apps start from one state. `tests/fixtures/ui/outline-*.txt`
//! is what each screen holds for assistive technology, and `tests/fixtures/ui/palette.json`
//! the palette's results on the palette screen.
//!
//! The mockups (docs/design/mockups) differ in what the apps do not have: the third project
//! (dotfiles), the llama.cpp version on the machine line, and on onboarding the frames of
//! step 2 (the fixture is step 1, Welcome, which needs no machine facts; the apps read
//! those differently). The Changes tab shows its first file, src/lexer.rs, and its diff.

use crate::app::{
    AppAction, AppModel, InspectorTab, ModelsView, Outcome, PaletteAction, Route, SavedState,
    SettingsSection, Step, UiAction, ViewMode,
    settings::{KeyChecked, KeyFrom, KeyRow, Loaded, SettingsOutcome},
};
use crate::state::AppState;
use low_types::overview::ModelsOverview;
use low_types::{
    AppEvent, ApprovalRequest, BlockKind, ContentBlock, Event, FileChangeSummary, ItemId, JobId,
    JobSpec, LocalState, Message, ModelRef, ModelRow, OpenSession, Origin, PermissionMode,
    PreviewKind, Project, ProjectId, ReasoningLevel, RequestId, Role, SessionId, SessionInfo,
    SessionMeta, SessionStats, SessionStatus, Snapshot, Todo, TodoStatus, ToolCall, ToolKind,
    ToolSummary, TranscriptItem, UnfinishedJob,
};
use low_types::{JobEvent, LoadParts, LoadStage, ProfileInfo, QueueId, QueuedMessage, UsageTotals};
use serde_json::{Value, json};
use std::path::PathBuf;

/// A mockup screen, by the name of its outline file ([`crate::outline::SCREENS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    Workspace,
    Terminal,
    Onboarding,
    SettingsProviders,
    Models,
    Palette,
    /// Attached files (plan-attachments 7.14): a sent message with two images and a PDF,
    /// and a tray with a ready image and a PDF that needs a choice ([`attach_tray`]). Not
    /// in [`Screen::ALL`] until its outline is proved (`outline-paused.txt`).
    Attach,
}

impl Screen {
    pub const ALL: [Screen; 6] = [
        Screen::Workspace,
        Screen::Terminal,
        Screen::Onboarding,
        Screen::SettingsProviders,
        Screen::Models,
        Screen::Palette,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Screen::Workspace => "workspace",
            Screen::Terminal => "terminal",
            Screen::Onboarding => "onboarding",
            Screen::SettingsProviders => "settings-providers",
            Screen::Models => "models",
            Screen::Palette => "palette",
            Screen::Attach => "attach",
        }
    }

    /// The window's content size the mockup draws, in points: what the outline is of
    /// (the panes docked at this width, 4.5).
    pub fn size(self) -> (f32, f32) {
        match self {
            Screen::Workspace | Screen::Terminal | Screen::Palette | Screen::Attach => {
                (1440.0, 932.0)
            }
            Screen::Models => (1440.0, 960.0),
            Screen::Onboarding | Screen::SettingsProviders => (1200.0, 772.0),
        }
    }

    /// The session on screen, when there is one.
    pub fn has_session(self) -> bool {
        matches!(
            self,
            Screen::Workspace | Screen::Terminal | Screen::Palette | Screen::Attach
        )
    }
}

/// What a screen shows: the app's model, and the session on screen when there is one.
pub struct ScreenState {
    pub model: AppModel,
    /// The session view of [`AppModel::active`].
    pub session: Option<AppState>,
}

/// The demo home every screen's paths are under.
pub const HOME: &str = "/Users/demo";

/// The wall clock of every screen, Unix seconds (UTC).
pub const NOW: i64 = 1_795_773_600;

/// The projects' ids.
pub const API_SERVER: &str = "7d40b2e91c35";
pub const NOTES_SITE: &str = "e04b7c2a91d3";

/// The session on screen: "Fix flaky parser test", waiting for an approval.
pub const ACTIVE: &str = "20261127-0915-k3f9aq";
/// Queued behind [`ACTIVE`] for the local model.
pub const QUEUED: &str = "20261127-0913-p2m7cx";
/// Runs on a cloud model.
pub const CLOUD: &str = "20261127-0908-w6n3re";

/// The local model the sessions share, and the paused download.
pub const LOCAL: &str = "bonsai-2.5-27b";
pub const DOWNLOAD: &str = "granite-4.2-8b";

/// The paused download's job.
pub const DOWNLOAD_JOB: u64 = 4;

/// The mockups' projects: api-server (pinned) and notes-site.
pub fn projects() -> Vec<Project> {
    let project = |id: &str, name: &str, pinned: bool| Project {
        scratch: false,
        id: ProjectId(id.into()),
        path: PathBuf::from(format!("{HOME}/code/{name}")),
        name: name.into(),
        last_opened: 1_795_770_900,
        pinned,
        trusted: true,
        trust_pending: false,
        missing: false,
    };
    vec![
        project(API_SERVER, "api-server", true),
        project(NOTES_SITE, "notes-site", false),
    ]
}

/// One saved session, with the state the host last said it is in.
pub struct Saved {
    pub meta: SessionMeta,
    pub status: SessionStatus,
    pub detail: Option<&'static str>,
}

/// The saved sessions of a project, newest first, as `sessions.list` lists them. `updated`
/// is the time of each one's last state.
pub fn saved(project: &ProjectId) -> Vec<Saved> {
    const MIN: i64 = 60;
    const DAY: i64 = 24 * 60 * MIN;
    let row = |id: &str,
               title: &str,
               model: &str,
               turns: u32,
               ago: i64,
               status: SessionStatus,
               detail: Option<&'static str>| Saved {
        meta: SessionMeta {
            forked_from: None,
            profile: None,
            id: SessionId(id.into()),
            title: title.into(),
            model: model.into(),
            turns,
            updated: NOW - ago,
            cost_usd: 0.0,
        },
        status,
        detail,
    };
    let local = "local/bonsai-2.5-27b";
    match project.0.as_str() {
        API_SERVER => vec![
            row(
                ACTIVE,
                "Fix flaky parser test",
                local,
                1,
                0,
                SessionStatus::NeedsApproval,
                Some("edit tests/parser.rs"),
            ),
            row(
                QUEUED,
                "Add retry to the fetch client",
                local,
                1,
                2 * MIN,
                SessionStatus::Queued,
                None,
            ),
            row(
                CLOUD,
                "Document the config options",
                "anthropic/claude-opus-5-5",
                2,
                5 * MIN,
                SessionStatus::Running,
                Some("Writing"),
            ),
            row(
                "20261127-0850-u8r4hz",
                "Upgrade dependencies",
                local,
                3,
                18 * MIN,
                SessionStatus::Finished,
                Some("6 files changed"),
            ),
        ],
        NOTES_SITE => vec![
            // A general session (plan-frontier 3.3): its profile is in its listing.
            {
                let mut r = row(
                    "20261126-0920-f5t1wd",
                    "Draft the 0.4 changelog",
                    "local/granite-4.2-8b",
                    2,
                    DAY,
                    SessionStatus::Failed,
                    Some("model ran out of memory"),
                );
                r.meta.profile = Some("general".into());
                r
            },
            row(
                "20261124-1010-d8w3nc",
                "Check for dead links",
                "local/granite-4.2-8b",
                4,
                3 * DAY,
                SessionStatus::Idle,
                None,
            ),
        ],
        _ => Vec::new(),
    }
}

/// The mockups' saved sessions of a project, newest first.
pub fn sessions(project: &ProjectId) -> Vec<SessionMeta> {
    saved(project).into_iter().map(|s| s.meta).collect()
}

fn from<T: serde::de::DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).expect("a fixture value of the right shape")
}

/// `models.overview`: a 16 GB Apple M5 with 10.6 GB for models; bonsai-2.5-27b runs for
/// two sessions (one has it, one waits) and is the default; granite-4.2-3b is installed
/// and stopped.
pub fn overview() -> ModelsOverview {
    let plan = |w: u64, kv: u64, c: u64, ctx: u32, kv_type: &str| {
        json!({"weights_mib": w, "kv_mib": kv, "compute_mib": c, "budget_mib": 10854,
               "ctx": ctx, "kv": kv_type})
    };
    let models = format!("{HOME}/.local/share/low/models");
    let entry = |id: &str, name: &str, about: &str, repo: &str, gb: f64, fit: &str, inst: bool| {
        json!({"id": id, "name": name, "about": about, "license": "Apache-2.0", "repo": repo,
               "smallest_gb": gb, "fit": fit, "installed": inst})
    };
    from(json!({
        "machine": {
            "os": "macos", "os_version": "macOS 27.0.1", "arch": "aarch64", "cpu": "Apple M5",
            "cpu_threads": 10, "ram_total_mb": 16384, "ram_available_mb": 4210,
            "apple_silicon": true,
            "gpus": [{"name": "Apple M5", "backend": "metal", "total_mb": 12124,
                      "free_mb": 2770, "unified": true}],
            "budget_mb": 10854, "server_binary": "/opt/homebrew/bin/llama-server"
        },
        "installed": [
            {"id": LOCAL, "model": "local/bonsai-2.5-27b",
             "path": format!("{models}/prism-ml/Ternary-Bonsai-2.5-27B-GGUF/Ternary-Bonsai-2.5-27B-Q2_0.gguf"),
             "bytes": 8_267_812_864u64,
             "source": "https://huggingface.co/prism-ml/Ternary-Bonsai-2.5-27B-GGUF/blob/9c41a7e/Ternary-Bonsai-2.5-27B-Q2_0.gguf",
             "fit": "fits", "ctx": 65536, "plan": plan(5530, 2150, 410, 65536, "q8_0")},
            {"id": "granite-4.2-3b", "model": "local/granite-4.2-3b",
             "path": format!("{models}/ibm-granite/granite-4.2-3b-GGUF/granite-4.2-3b-Q4_K_M.gguf"),
             "bytes": 2_034_219_520u64,
             "source": "https://huggingface.co/ibm-granite/granite-4.2-3b-GGUF/blob/5f0e2d1/granite-4.2-3b-Q4_K_M.gguf",
             "fit": "fits", "ctx": 65536, "plan": plan(1940, 1150, 433, 65536, "f16")}
        ],
        "running": [
            {"model": LOCAL, "pid": 48211, "port": 51234, "ctx": 65536, "started": NOW - 1800,
             "owned": true, "memory": plan(5530, 2150, 410, 65536, "q8_0"),
             "sessions": [ACTIVE, QUEUED], "holder": ACTIVE, "queued": [QUEUED]}
        ],
        "catalog": [
            entry("granite-4.2-3b", "IBM Granite 4.2 3B", "dense 3B, thinking on request",
                  "ibm-granite/granite-4.2-3b-GGUF", 1.5, "fits", true),
            entry("qwen3.5-4b", "Qwen3.5 4B", "4B, hybrid attention",
                  "ggml-org/Qwen3.5-4B-GGUF", 3.0, "fits", false),
            entry(DOWNLOAD, "IBM Granite 4.2 8B", "dense 8B, thinking on request",
                  "ibm-granite/granite-4.2-8b-GGUF", 3.4, "fits", false),
            entry(LOCAL, "PrismML Ternary Bonsai 2.5 27B",
                  "27B with ternary weights, hybrid attention, reasoning levels",
                  "prism-ml/Ternary-Bonsai-2.5-27B-GGUF", 6.0, "tight", true),
            entry("gemma-4-12b", "Gemma 4 12B", "12B, sliding-window attention",
                  "ggml-org/gemma-4-12B-it-GGUF", 7.2, "fits", false),
            entry("gemma-4-26b-a4b", "Gemma 4 26B A4B", "26B mixture of experts (4B active)",
                  "ggml-org/gemma-4-26B-A4B-it-GGUF", 14.6, "no_fit", false)
        ]
    }))
}

/// The default model (config.toml's `default_model`, and `hello`'s).
pub const DEFAULT_MODEL: &str = "local/bonsai-2.5-27b";

/// `models.list`: the two local models and the cloud model a key gives.
pub fn model_rows() -> Vec<ModelRow> {
    from(json!([
        {"id": "local/bonsai-2.5-27b", "name": LOCAL, "provider": "local",
         "group": "Local models", "source": "local",
         "state": {"type": "ready", "data": {"port": 51234, "ctx": 65536, "owned": true}},
         "fit": "fits", "read_tps": 118.0},
        {"id": "local/granite-4.2-3b", "name": "granite-4.2-3b", "provider": "local",
         "group": "Local models", "source": "local", "state": {"type": "stopped"},
         "fit": "fits", "read_tps": 412.5},
        {"id": "anthropic/claude-opus-5-5", "name": "claude-opus-5-5", "provider": "anthropic",
         "group": "Anthropic", "source": "api_key"}
    ]))
}

/// The local model's server is ready (`app.event` `server`).
pub fn server_state() -> (String, LocalState) {
    (
        LOCAL.to_string(),
        LocalState::Ready {
            port: 51234,
            ctx: 65536,
            owned: true,
        },
    )
}

/// Who has the local model and who waits (`app.event` `queue`).
pub fn queue() -> (String, Option<SessionId>, Vec<SessionId>) {
    (
        LOCAL.to_string(),
        Some(SessionId(ACTIVE.into())),
        vec![SessionId(QUEUED.into())],
    )
}

/// The download of granite-4.2-8b, paused at 2.1 of 3.4 GB (`jobs.list` lists it as
/// `cancelled`).
pub fn paused_download() -> UnfinishedJob {
    UnfinishedJob {
        id: JobId(DOWNLOAD_JOB),
        spec: JobSpec::Pull {
            spec: DOWNLOAD.into(),
            file: None,
        },
        title: format!("Download {DOWNLOAD}"),
        done: 2_254_857_830,
        total: 3_650_722_201,
        error: None,
        updated: NOW - 600,
    }
}

/// A local model loading at a stage, against a recorded load: about 9 s left (5.10).
pub fn loading_state() -> LocalState {
    LocalState::Loading {
        needed_mib: Some(8090),
        budget_mib: Some(10_854),
        stage: Some(LoadStage::Weights),
        progress: Some(0.4),
        eta_ms: Some(9000),
        parts: Some(LoadParts {
            weights_mib: 5530,
            kv_mib: 2150,
            compute_mib: 410,
        }),
    }
}

/// A download's progress with its transfer rate (14 MB/s), for Activity (F4-03).
pub fn download_progress() -> JobEvent {
    JobEvent::Progress {
        done: 2_254_857_830,
        total: 3_650_722_201,
        note: String::new(),
        rate: Some(14_680_064),
    }
}

/// The profiles `profiles.list` gives: the three built-in ones.
pub fn profiles() -> Vec<ProfileInfo> {
    [
        (
            "code",
            "Code",
            "LOW, an AI coding assistant that works in the user's project",
        ),
        (
            "general",
            "General",
            "Works with the files in this folder: documents, data, notes and scripts",
        ),
        ("research", "Research", "Find, read, compare and cite"),
    ]
    .map(|(id, name, about)| ProfileInfo {
        id: id.into(),
        name: name.into(),
        about: about.into(),
        builtin: true,
        default_mode: None,
        tools: Vec::new(),
    })
    .to_vec()
}

/// A week's totals with the turns they took, for the "per turn" words (L-07).
pub fn usage_with_turns() -> UsageTotals {
    UsageTotals {
        requests: 412,
        turns: Some(12),
        ..Default::default()
    }
}

/// config.toml as `settings.get` gives it, defaults filled in.
pub fn config() -> Value {
    json!({
        "default_model": DEFAULT_MODEL, "default_effort": null,
        "ui": {"frontend": "app", "theme": "low-dark", "show_thinking": false,
               "follow_system": false, "theme_light": "low-light", "theme_dark": "low-dark",
               "mouse": true, "reasoning": "notes", "intro": "once"},
        "app": {"default_view": "rich", "on_start": "reopen", "send_key": "enter",
                "density": "comfortable", "text_scale": 100, "wide_transcript": false,
                "tool_steps": "grouped", "wrap_code": false, "reduce_motion": false,
                "motion": "auto", "intro": "always", "low_memory": "auto",
                "notify": {"finished": true, "needs_user": true, "failed": true,
                           "downloads": true, "background_only": true, "sound": false}},
        "providers": {"openrouter": {"type": "openrouter",
                                     "base_url": "https://openrouter.ai/api/v1",
                                     "api_key_env": "OPENROUTER_API_KEY", "headers": {},
                                     "models": []}},
        "local": {"server_binary": null, "keep_alive": "session", "models": [],
                  "port": null, "gpu_headroom_mib": 1024, "idle_minutes": 15},
        "context": {"cloud_max_tokens": 200000, "max_read_secs_per_result": 15.0,
                    "cloud_result_cap": 10000, "warn_pct": 70, "compact_pct_local": 90,
                    "compact_pct_cloud": 80, "auto_compact": true},
        "permissions": {"default_mode": "ask", "allow": ["read", "bash(cargo test*)"],
                        "ask": [], "deny": ["bash(rm -rf*)"], "add_dirs": []},
        "memory": {"files": ["LOW.md", "AGENTS.md"], "budget_local": 2000,
                   "budget_cloud": 8000},
        "anthropic": {"fallbacks": "default"},
        "keys": {},
        "agent": {"narrate": "on"},
        "cache": {"stable_ttl": "1h", "tail_ttl": "5m"}
    })
}

/// Where each provider's key comes from (`keys.status`): Anthropic's is in the keychain,
/// OpenAI has none, OpenRouter's is in the environment.
pub fn keys() -> Vec<KeyRow> {
    vec![
        KeyRow {
            provider: "anthropic".into(),
            from: KeyFrom::Keychain,
            // Tested an hour ago, 420 ms (`<state>/providers.toml`).
            checked: Some(KeyChecked {
                at_ms: (NOW - 3600) * 1000,
                ok: true,
                latency_ms: Some(420),
            }),
        },
        KeyRow {
            provider: "openai".into(),
            from: KeyFrom::Missing,
            checked: None,
        },
        KeyRow {
            provider: "openrouter".into(),
            from: KeyFrom::Env("OPENROUTER_API_KEY".into()),
            checked: None,
        },
    ]
}

/// The session on screen when it was attached, before [`session_events`]: in api-server,
/// on the local model, asking before edits, medium effort.
pub fn session_snapshot() -> Snapshot {
    Snapshot {
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId(ACTIVE.into()),
            cwd: format!("{HOME}/code/api-server"),
            title: Some("Fix flaky parser test".into()),
            created: "2026-11-27T09:15:02Z".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: from(json!({
            "window": 65536, "used": 18200, "reserved_output": 6553, "free": 40783,
            "by": {"system": 414, "tools": 1376, "memory": 310, "pins": 0, "user": 96,
                   "assistant": 1730, "thinking": 0, "tool_results": 14274, "images": 0},
            "cached_prefix": 17900, "read_tps": 118.0, "full_reread_secs": 154.2,
            "warn_at": 45875, "compact_at": 58982, "epoch": 0
        })),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        // Sent while the turn waits for its approval: "Send now" steers with it (F5-05).
        queued: vec![QueuedMessage {
            id: QueueId(1),
            text: "Also run clippy once the tests pass".into(),
        }],
        mode: PermissionMode::Ask,
        model: ModelRef::new("local", LOCAL),
        reasoning: Some(ReasoningLevel::Medium),
        reasoning_control: None,
        stats: SessionStats::default(),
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

/// What the engine said of the session's one turn so far: it explored, thought, edited the
/// lexer, ran the tests, and waits for an approval to edit the test.
pub fn session_events() -> Vec<Event> {
    let item = |id: u64, origin: Origin, message: Message| TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn: 1,
        origin,
        message,
        tokens: Default::default(),
        shown: Default::default(),
    };
    // An answer and the tool calls it made, in order: a call's handle is its place among
    // the turn's calls (`#1.5`, ui-spec 5.19).
    let answer = |id: u64, text: &str, calls: &[(&str, &str)]| {
        let mut content = Vec::new();
        if !text.is_empty() {
            content.push(ContentBlock::Text { text: text.into() });
        }
        content.extend(calls.iter().map(|(call, name)| ContentBlock::ToolUse {
            id: (*call).into(),
            name: (*name).into(),
            input: json!({}),
            raw: None,
        }));
        item(
            id,
            Origin::Assistant,
            Message::new(Role::Assistant, content),
        )
    };
    let tool = |call: &str, name: &str, title: &str, ok: bool, detail: &str, tokens: u32| {
        vec![
            Event::ToolStarted {
                call: call.into(),
                name: name.into(),
                title: title.into(),
                label: None,
            },
            Event::ToolFinished {
                call: call.into(),
                summary: ToolSummary {
                    ok,
                    title: title.into(),
                    detail: Some(detail.into()),
                    tokens,
                    elapsed_ms: 1200,
                    spilled: None,
                    ..Default::default()
                },
            },
        ]
    };
    let change = |path: &str, created: bool, added: u32, removed: u32| FileChangeSummary {
        path: path.into(),
        created,
        added,
        removed,
        edits: 1,
        ..Default::default()
    };
    let todo = |id: u32, text: &str, status: TodoStatus| Todo {
        id,
        text: text.into(),
        status,
    };
    let first = "The lexer's peek() calls next() to fill its buffer, and next() skips a comment \
                 that ends a chunk a second time. I'll make peek() scan one token without \
                 advancing, then run the parser tests.";
    let second = "The fix works: the newline now comes before the next identifier. The test \
                  still expects the old order, so I'll update its expectation.";
    let mut ev = vec![
        Event::ItemCommitted(item(
            1,
            Origin::User,
            Message::user_text(
                "The parser test tokens_after_comment fails about one run in five. Find out \
                 why and fix it.",
            ),
        )),
        Event::TurnStarted { turn: 1 },
        Event::Todos {
            todos: vec![
                todo(1, "Reproduce the failure", TodoStatus::Done),
                todo(2, "Find the cause", TodoStatus::Done),
                todo(3, "Make peek() scan without advancing", TodoStatus::Done),
                todo(
                    4,
                    "Update the parser test's expectation",
                    TodoStatus::InProgress,
                ),
                todo(5, "Run the whole suite", TodoStatus::Pending),
            ],
        },
    ];
    // The calls that explored, made before any words.
    ev.push(Event::ItemCommitted(answer(
        2,
        "",
        &[
            ("c1", "read"),
            ("c2", "grep"),
            ("c3", "read"),
            ("c4", "read"),
        ],
    )));
    ev.extend(tool(
        "c1",
        "read",
        "read tests/parser.rs:1-150",
        true,
        "150 of 212 lines",
        1432,
    ));
    ev.extend(tool(
        "c2",
        "grep",
        "grep peek",
        true,
        "9 matches in 3 files",
        310,
    ));
    ev.extend(tool(
        "c3",
        "read",
        "read src/lexer.rs:1-120",
        true,
        "120 of 240 lines",
        1180,
    ));
    ev.extend(tool(
        "c4",
        "read",
        "read src/lexer.rs:120-240",
        true,
        "121 of 240 lines",
        1203,
    ));
    ev.extend([
        Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: false,
        },
        Event::ThinkingDelta {
            index: 0,
            text: "peek() fills the buffer with next(), and next() skips trivia twice when a \
                   comment ends the chunk."
                .into(),
        },
        Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        },
        Event::TextDelta {
            index: 1,
            text: first.into(),
        },
        Event::ItemCommitted(answer(3, first, &[("c5", "edit"), ("c6", "bash")])),
    ]);
    ev.extend(tool(
        "c5",
        "edit",
        "edit src/lexer.rs",
        true,
        "22 lines changed",
        96,
    ));
    ev.push(Event::Changes {
        files: vec![
            // The design pass's kinds (plan-design-pass 1.9): a changed file of two
            // hunks, one with long lines; a new file; a deleted file; a binary file.
            FileChangeSummary {
                hunks: Some(2),
                ..change("src/lexer.rs", false, 18, 4)
            },
            FileChangeSummary {
                hunks: Some(1),
                ..change("tests/lexer_peek.rs", true, 24, 0)
            },
            FileChangeSummary {
                hunks: Some(1),
                deleted: true,
                ..change("src/old_tokens.rs", false, 0, 86)
            },
            FileChangeSummary {
                hunks: Some(0),
                binary: true,
                ..change("assets/logo.png", false, 0, 0)
            },
        ],
    });
    ev.extend(tool(
        "c6",
        "bash",
        "bash cargo test parser",
        false,
        "exit 101",
        412,
    ));
    ev.extend([
        Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        },
        Event::TextDelta {
            index: 0,
            text: second.into(),
        },
        Event::ItemCommitted(answer(4, second, &[("c7", "edit")])),
        Event::ToolStarted {
            call: "c7".into(),
            name: "edit".into(),
            title: "edit tests/parser.rs".into(),
            label: None,
        },
        Event::ApprovalRequested(ApprovalRequest {
            id: RequestId(1),
            call: ToolCall {
                id: "c7".into(),
                name: "edit".into(),
                input: json!({"path": "tests/parser.rs",
                              "old": "kinds(&toks), vec![Ident, Comment, Ident, Newline]",
                              "new": "kinds(&toks), vec![Ident, Comment, Newline, Ident]"}),
            },
            kind: ToolKind::Edit,
            title: "edit tests/parser.rs".into(),
            label: None,
            preview: Some(
                "--- a/tests/parser.rs\n+++ b/tests/parser.rs\n\
                 @@ -118,7 +118,7 @@ fn tokens_after_comment() {\n \
                 \x20   let toks = lex(\"a // note\\nb\");\n \
                 \x20   assert_eq!(\n\
                 -        kinds(&toks), vec![Ident, Comment, Ident, Newline]\n\
                 +        kinds(&toks), vec![Ident, Comment, Newline, Ident]\n \
                 \x20   );\n"
                    .into(),
            ),
            preview_kind: PreviewKind::Diff,
            risk: Vec::new(),
            suggested_rule: Some("edit(tests/*)".into()),
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: None,
        }),
        // The Changes tab opens on its first file (6.1.5) and asks for its diff.
        Event::Diff {
            path: "src/lexer.rs".into(),
            unified: LEXER_DIFF.into(),
            rev: "5f1c2a9e07b3d468".into(),
        },
    ]);
    ev
}

/// The diff of src/lexer.rs the Changes tab shows (`session.diff`): two hunks, the second
/// with a line too long for the panel at 360 (plan-design-pass 1.2).
pub const LEXER_DIFF: &str = "--- a/src/lexer.rs
+++ b/src/lexer.rs
@@ -40,8 +40,8 @@ impl Lexer {
     /// Look at the next token.
     pub fn peek(&mut self) -> Option<&Token> {
         if self.buf.is_empty() {
-            let tok = self.next()?;
+            let tok = self.scan()?;
             self.buf.push_back(tok);
         }
         self.buf.front()
     }
@@ -58,10 +58,11 @@ impl Lexer {
     pub fn next(&mut self) -> Option<Token> {
         if let Some(tok) = self.buf.pop_front() {
             return Some(tok);
         }
-        self.skip_trivia();
-        let start = self.pos;
-        self.read_token(start)
+        // scan() skips trivia once, so a comment that ends a chunk is not skipped a second time.
+        let tok = self.scan()?;
+        self.last = Some(tok.kind);
+        Some(tok)
     }
\x20
     fn scan(&mut self) -> Option<Token> {
";

/// The session on screen: [`session_snapshot`] with [`session_events`] applied.
pub fn session() -> AppState {
    let mut s = AppState::new(&session_snapshot(), false);
    for e in session_events() {
        s.apply(&e);
    }
    s
}

/// A turn that searched the web, for the search step's captures (`ui_fixtures` writes it
/// as `screens/search.jsonl`, the workspace screen with this session on it): a question,
/// an answer that searched twice (five results, then a search that failed) and cites two
/// pages, as Claude's blocks come.
pub fn search_events() -> Vec<Event> {
    let item =
        |id: u64, origin: Origin, message: Message, shown: low_types::Shown| TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn: 1,
            origin,
            message,
            tokens: Default::default(),
            shown,
        };
    let opaque = |raw: Value| ContentBlock::Opaque {
        origin: low_types::ProviderKind::Anthropic,
        raw: raw.to_string(),
    };
    let results = [
        (
            "https://blog.rust-lang.org/2027/02/20/Rust-2027.html",
            "Announcing Rust 2027",
        ),
        (
            "https://doc.rust-lang.org/edition-guide/rust-2027/index.html",
            "Rust 2027 - The Rust Edition Guide",
        ),
        (
            "https://github.com/rust-lang/rust/releases",
            "Releases · rust-lang/rust",
        ),
        (
            "https://lwn.net/Articles/1010101/",
            "What's new in Rust 2027 [LWN.net]",
        ),
        (
            "https://www.reddit.com/r/rust/comments/2027/",
            "Rust 2027 is out : r/rust",
        ),
    ];
    let answer = "Rust 2027 is out. The edition makes `gen` blocks stable, lets closures \
                  capture by move per field, and turns the lexer's `peek()` lint on by \
                  default.";
    let blocks = vec![
        opaque(json!({"type": "server_tool_use", "id": "srvtoolu_01",
            "name": "web_search", "input": {"query": "rust 2027 edition release"}})),
        opaque(
            json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_01",
            "content": results.iter().map(|(url, title)| json!({"type": "web_search_result",
                "url": url, "title": title, "encrypted_content": "…"})).collect::<Vec<_>>()}),
        ),
        opaque(json!({"type": "server_tool_use", "id": "srvtoolu_02",
            "name": "web_search", "input": {"query": "rust 2027 gen blocks"}})),
        opaque(
            json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_02",
            "content": {"type": "web_search_tool_result_error",
                "error_code": "max_uses_exceeded"}}),
        ),
        ContentBlock::Text {
            text: answer.into(),
        },
    ];
    let shown = low_types::Shown {
        sources: vec![
            low_types::WebSource::new(results[0].0, results[0].1),
            low_types::WebSource::new(results[3].0, results[3].1),
        ],
        ..Default::default()
    };
    vec![
        Event::ItemCommitted(item(
            1,
            Origin::User,
            Message::user_text("What changed in the Rust 2027 edition?"),
            Default::default(),
        )),
        Event::TurnStarted { turn: 1 },
        Event::ItemCommitted(item(
            2,
            Origin::Assistant,
            Message::new(Role::Assistant, blocks),
            shown,
        )),
    ]
}

/// The session of the search step's captures: [`session_snapshot`] with
/// [`search_events`] applied, the turn over.
pub fn search_session() -> AppState {
    let mut snap = session_snapshot();
    snap.queued = Vec::new();
    snap.model = ModelRef::new("anthropic", "claude-opus-5-5");
    let mut s = AppState::new(&snap, false);
    for e in search_events() {
        s.apply(&e);
    }
    s.busy = false;
    s.phase = crate::state::Phase::Idle;
    s
}

/// The same turn as [`search_events`] while the provider still searches: the question,
/// the first search done (as the answer will keep it), the second running with its query
/// typed, as [`Event::HostedTool`]s come. The answer's commit ([`search_events`]' last
/// event) then finishes it.
pub fn live_search_events() -> Vec<Event> {
    use low_types::{HostedCall, HostedPhase, WebSearch};
    let all = search_events();
    let Event::ItemCommitted(answer) = &all[2] else {
        unreachable!("the answer is the third event")
    };
    let done = low_types::search::web_searches(&answer.message.content);
    let mut out = all[..2].to_vec();
    out.push(Event::HostedTool(HostedCall {
        index: 0,
        phase: HostedPhase::Started,
        search: WebSearch {
            id: done[0].1.id.clone(),
            ..Default::default()
        },
    }));
    out.push(Event::HostedTool(HostedCall {
        index: 0,
        phase: HostedPhase::Done,
        search: done[0].1.clone(),
    }));
    out.push(Event::HostedTool(HostedCall {
        index: 2,
        phase: HostedPhase::Running,
        search: WebSearch {
            id: done[1].1.id.clone(),
            query: done[1].1.query.clone(),
            ..Default::default()
        },
    }));
    out
}

/// The session of the live search captures (`ui_fixtures` writes it as
/// `screens/live-search.jsonl`): [`session_snapshot`] with [`live_search_events`] applied,
/// the turn running its second search.
pub fn live_search_session() -> AppState {
    let mut snap = session_snapshot();
    snap.queued = Vec::new();
    snap.model = ModelRef::new("anthropic", "claude-opus-5-5");
    let mut s = AppState::new(&snap, false);
    for e in live_search_events() {
        s.apply(&e);
    }
    s
}

/// A blob id of the attach screen's files: `n` repeated.
fn blob(n: &str) -> low_types::BlobId {
    low_types::BlobId(n.repeat(32))
}

/// The files the attach screen's first message carried: two images and a PDF.
pub fn attach_files() -> Vec<low_types::FileBlock> {
    use low_types::{FileBlock, FileFacts, FileForm, FileKind};
    let file = |n: u32, id: &str, name: &str, media: &str, kind, bytes, facts| FileBlock {
        blob: blob(id),
        name: name.into(),
        media_type: media.into(),
        kind,
        bytes,
        facts,
        n,
        form: FileForm::Auto,
        part: None,
        edge: None,
    };
    vec![
        file(
            1,
            "a1",
            "screenshot.png",
            "image/png",
            FileKind::Image,
            412_300,
            FileFacts {
                width: Some(2576),
                height: Some(1449),
                ..FileFacts::default()
            },
        ),
        file(
            2,
            "b2",
            "diagram.png",
            "image/png",
            FileKind::Image,
            96_200,
            FileFacts {
                width: Some(1200),
                height: Some(800),
                ..FileFacts::default()
            },
        ),
        file(
            3,
            "c3",
            "report.pdf",
            "application/pdf",
            FileKind::Pdf,
            1_843_200,
            FileFacts {
                pages: Some(12),
                text_layer: Some(true),
                text_bytes: Some(31_880),
                ..FileFacts::default()
            },
        ),
    ]
}

/// The attach screen's turn: a question with three files, and an answer that cites the
/// PDF's page 3 by its handle.
pub fn attach_events() -> Vec<Event> {
    let item = |id: u64, origin: Origin, message: Message| TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn: 1,
        origin,
        message,
        tokens: Default::default(),
        shown: Default::default(),
    };
    let mut content: Vec<ContentBlock> =
        attach_files().into_iter().map(ContentBlock::File).collect();
    content.push(ContentBlock::Text {
        text: "What changed between these two, and does the report mention it?".into(),
    });
    let answer = "The diagram adds a retry step between the client and the queue. The \
                  report mentions it once, on page 3 (#1.f3:p3), as planned work.";
    vec![
        Event::ItemCommitted(item(1, Origin::User, Message::new(Role::User, content))),
        Event::TurnStarted { turn: 1 },
        Event::ItemCommitted(item(2, Origin::Assistant, Message::assistant_text(answer))),
    ]
}

/// What a Claude model takes of attached files, for the attach screen (plan 4.2).
pub fn attach_inputs() -> low_types::InputLimits {
    low_types::InputLimits {
        route: low_types::Route::Anthropic,
        vision: true,
        pdf: true,
        image_types: ["image/png", "image/jpeg", "image/gif", "image/webp"]
            .map(String::from)
            .to_vec(),
        image_edge: 2576,
        image_max_bytes: 5 * 1024 * 1024,
        image_tokens: low_types::ImageTokens::Patch {
            px: 28,
            max_tokens: 4784,
            times_1000: 1000,
        },
        max_images: 600,
        pdf_max_pages: 600,
        pdf_max_bytes: 8 * 1024 * 1024,
        pdf_page_tokens: 1568,
        pdf_detail: false,
        files_room: None,
    }
}

/// The session of the attach screen: [`session_snapshot`] on a Claude model with
/// [`attach_events`] applied, the turn over.
pub fn attach_session() -> AppState {
    let mut snap = session_snapshot();
    snap.queued = Vec::new();
    snap.model = ModelRef::new("anthropic", "claude-opus-5-5");
    snap.vision = Some(true);
    snap.inputs = Some(attach_inputs());
    let mut s = AppState::new(&snap, false);
    for e in attach_events() {
        s.apply(&e);
    }
    s.busy = false;
    s.phase = crate::state::Phase::Idle;
    s
}

/// The attach screen's tray: a pasted image, ready, and a PDF too long for the chat,
/// waiting for a choice. Each as `attach.stage` and `attach.plan` would answer it.
pub fn attach_tray() -> Vec<(low_types::StagedFile, low_types::FilePlan)> {
    use crate::attach::{self as words, Choice, offer};
    use low_types::{
        FileFacts, FileForm, FileKind, FilePart, FilePlan, FileSend, Level, Offer, OfferId, SentAs,
        StagedFile,
    };
    let pasted = StagedFile {
        blob: blob("d4"),
        name: "Pasted image".into(),
        media_type: "image/png".into(),
        kind: FileKind::Image,
        bytes: 398_100,
        facts: FileFacts {
            width: Some(2576),
            height: Some(1449),
            ..FileFacts::default()
        },
        thumb: None,
    };
    let manual = StagedFile {
        blob: blob("e5"),
        name: "manual.pdf".into(),
        media_type: "application/pdf".into(),
        kind: FileKind::Pdf,
        bytes: 9_400_000,
        facts: FileFacts {
            pages: Some(212),
            text_layer: Some(true),
            text_bytes: Some(380_000),
            ..FileFacts::default()
        },
        thumb: None,
    };
    let block = |f: &StagedFile, n: u32| low_types::FileBlock {
        blob: f.blob.clone(),
        name: f.name.clone(),
        media_type: f.media_type.clone(),
        kind: f.kind,
        bytes: f.bytes,
        facts: f.facts.clone(),
        n,
        form: FileForm::Auto,
        part: None,
        edge: None,
    };
    let mut image = FilePlan {
        sent: SentAs::Native,
        tokens: 4784,
        bytes: 398_100,
        secs: None,
        width: Some(2576),
        height: Some(1449),
        part: None,
        facts: String::new(),
        level: Level::Info,
        note: None,
        short: None,
        offers: Vec::new(),
    };
    image.facts = words::facts(&block(&pasted, 1), &image, false);
    let choice = Choice::TooLong {
        name: manual.name.clone(),
        tokens: 310_000,
        room: 182_000,
    };
    let send = |form, part| FileSend {
        form,
        part,
        ..FileSend::auto(manual.blob.clone())
    };
    let mut pdf = FilePlan {
        sent: SentAs::Native,
        tokens: 310_000,
        bytes: manual.bytes,
        secs: None,
        width: None,
        height: None,
        part: None,
        facts: String::new(),
        level: Level::Warn,
        note: Some(choice.sentence()),
        short: Some(choice.short().into()),
        offers: vec![
            Offer {
                id: OfferId::Pages,
                label: offer::pages([1, 58]),
                send: Some(send(
                    FileForm::Native,
                    Some(FilePart {
                        pages: Some([1, 58]),
                        lines: None,
                    }),
                )),
            },
            Offer {
                id: OfferId::Text,
                label: offer::as_text(96_000),
                send: Some(send(FileForm::Text, None)),
            },
            Offer {
                id: OfferId::Remove,
                label: offer::REMOVE.into(),
                send: None,
            },
        ],
    };
    pdf.facts = words::facts(&block(&manual, 2), &pdf, false);
    vec![(pasted, image), (manual, pdf)]
}

/// Set the clock to `unix`.
fn clock(m: &mut AppModel, unix: i64) {
    m.apply(AppAction::Clock {
        unix,
        utc_offset: 0,
    });
}

/// The state of `screen`.
pub fn screen(screen: Screen) -> ScreenState {
    let onboarding = screen == Screen::Onboarding;
    let mut m = AppModel::new(!onboarding);
    m.start(&SavedState::default());
    let (width, height) = screen.size();
    m.apply(AppAction::Ui(UiAction::WindowSize { width, height }));
    clock(&mut m, NOW);
    if onboarding {
        m.route = Route::Onboarding(Step::Welcome);
        return ScreenState {
            model: m,
            session: None,
        };
    }
    m.apply(AppAction::Done(Outcome::Projects(projects())));
    m.apply(AppAction::Done(Outcome::Profiles {
        profiles: profiles(),
        default: "code".into(),
    }));
    for p in projects() {
        m.apply(AppAction::Done(Outcome::Sessions {
            project: p.id.clone(),
            list: sessions(&p.id),
        }));
    }
    // Each state as it arrived, at the time it did (the row's time).
    let mut states: Vec<Saved> = projects().iter().flat_map(|p| saved(&p.id)).collect();
    states.sort_by_key(|s| s.meta.updated);
    for s in states {
        clock(&mut m, s.meta.updated);
        m.apply(AppAction::Host(AppEvent::Status {
            id: s.meta.id,
            status: s.status,
            detail: s.detail.map(str::to_string),
        }));
    }
    clock(&mut m, NOW);
    // The local models.
    m.apply(AppAction::Done(Outcome::Models {
        overview: Ok(Box::new(overview())),
        default_model: Some(DEFAULT_MODEL.into()),
        models_dir: format!("{HOME}/.local/share/low/models"),
    }));
    m.apply(AppAction::Done(Outcome::ModelRows(model_rows())));
    let (model, state) = server_state();
    m.apply(AppAction::Host(AppEvent::Server { model, state }));
    let (model, holder, waiting) = queue();
    m.apply(AppAction::Host(AppEvent::Queue {
        model,
        holder,
        waiting,
    }));
    m.apply(AppAction::Done(Outcome::Unfinished(
        vec![paused_download()],
    )));
    // The session on screen, its engine running, the inspector open on Changes.
    let session = screen.has_session().then(|| {
        let (project, id) = (ProjectId(API_SERVER.into()), SessionId(ACTIVE.into()));
        m.apply(AppAction::Ui(UiAction::SelectSession {
            project: project.clone(),
            id: id.clone(),
        }));
        m.apply(AppAction::Done(Outcome::Opened {
            request: OpenSession::Resume {
                project: project.clone(),
                id: id.clone(),
            },
            id: id.clone(),
            project,
            model: DEFAULT_MODEL.into(),
        }));
        let state = match screen {
            Screen::Attach => attach_session(),
            _ => session(),
        };
        m.apply(AppAction::SessionFacts {
            id: id.clone(),
            facts: crate::app::SessionFacts::of(&state),
        });
        // The attach screen's inspector is closed (outline-attach.txt).
        if screen != Screen::Attach {
            m.apply(AppAction::Ui(UiAction::ShowInspector(InspectorTab::Review)));
        }
        if screen == Screen::Terminal {
            m.apply(AppAction::Ui(UiAction::SetView {
                id,
                view: ViewMode::Terminal,
            }));
        }
        state
    });
    match screen {
        Screen::SettingsProviders => {
            m.apply(AppAction::Ui(UiAction::OpenSettings(
                SettingsSection::Providers,
            )));
            m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
                Box::new(Loaded {
                    config: config(),
                    error: None,
                    keys: keys(),
                    accounts: Vec::new(),
                    themes: Vec::new(),
                    theme: "low-dark".into(),
                    show_thinking: false,
                    facts: Default::default(),
                }),
            ))));
            m.route = Route::Settings(SettingsSection::Providers);
        }
        Screen::Models => {
            m.apply(AppAction::Ui(UiAction::OpenModels(ModelsView::Library)));
            m.route = Route::Models(ModelsView::Library);
        }
        Screen::Palette => {
            m.apply(AppAction::Ui(UiAction::Palette(PaletteAction::Open(None))));
        }
        _ => m.route = Route::Workspace,
    }
    // What the actions above raised as toasts is not part of the mockups.
    m.toasts.clear();
    ScreenState { model: m, session }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::CellKind;
    use std::path::Path;

    #[test]
    fn every_screen_has_its_route_and_its_outline_name() {
        for s in Screen::ALL {
            let st = screen(s);
            assert!(crate::outline::SCREENS.contains(&s.name()));
            assert_eq!(
                matches!(st.model.route, Route::Onboarding(_)),
                s == Screen::Onboarding
            );
            assert_eq!(st.session.is_some(), s.has_session());
            assert_eq!(st.model.active.is_some(), s.has_session(), "{s:?}");
            if s != Screen::Onboarding {
                assert_eq!(st.model.projects.len(), 2);
            }
        }
        assert!(screen(Screen::Palette).model.palette.open);
        assert!(matches!(
            screen(Screen::Models).model.route,
            Route::Models(ModelsView::Library)
        ));
        assert!(matches!(
            screen(Screen::SettingsProviders).model.route,
            Route::Settings(SettingsSection::Providers)
        ));
    }

    #[test]
    fn the_session_waits_for_its_approval_after_ten_cells() {
        let s = session();
        let kinds: Vec<CellKind> = s.cells.iter().map(|c| c.kind).collect();
        use CellKind::*;
        assert_eq!(
            kinds,
            [
                User, Tool, Tool, Tool, Tool, Thinking, Assistant, Tool, Tool, Assistant, Tool
            ]
        );
        assert_eq!(s.pending.len(), 1);
        // A changed, a new, a deleted and a binary file (the design pass's kinds).
        assert_eq!(s.changes.len(), 4);
        assert_eq!(s.todos.len(), 5);
        assert!(s.busy);
    }

    #[test]
    fn the_sidebar_has_every_state_of_the_mockup() {
        let m = screen(Screen::Workspace).model;
        let state = |id: &str| m.statuses.get(&SessionId(id.into())).copied();
        assert_eq!(state(ACTIVE), Some(SessionStatus::NeedsApproval));
        assert_eq!(state(QUEUED), Some(SessionStatus::Queued));
        assert_eq!(state(CLOUD), Some(SessionStatus::Running));
        assert_eq!(m.models.downloads.len(), 1);
        assert!(m.toasts.is_empty());
    }

    /// `tests/fixtures/ui/palette.json`: the palette screen's results for the four queries
    /// of 12.4 (E9, M9), as `low_view::palette` gives them. `LOW_BLESS=1` writes the file.
    #[test]
    fn palette_json_is_the_palette_screen_s_results() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ui/palette.json");
        let want = palette_json();
        if std::env::var_os("LOW_BLESS").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "palette.json is not what low_view::palette gives on the palette screen; run \
             LOW_BLESS=1 cargo test -p low-view --features fixtures palette_json"
        );
    }

    /// `tests/fixtures/ui/settings-rows.json`: every row of the Settings pages
    /// (`low_view::app::settings::ROWS`), for the macOS app's own list to be checked
    /// against (ui-spec.md 12.7). `LOW_BLESS=1` writes the file.
    #[test]
    fn settings_rows_json_is_the_settings_rows() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui/settings-rows.json");
        let want = settings_rows_json();
        if std::env::var_os("LOW_BLESS").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "settings-rows.json is not low_view::app::settings::ROWS; run \
             LOW_BLESS=1 cargo test -p low-view --features fixtures settings_rows_json"
        );
    }

    fn settings_rows_json() -> String {
        use crate::app::settings::Section as S;
        use crate::app::settings::{Control, ROWS, Store};
        // Rows only the egui app shows; their store is the egui app's own business.
        const EGUI_ONLY: &[&str] = &["advanced.renderer"];
        let section = |s: S| match s {
            S::General => "general",
            S::Appearance => "appearance",
            S::Providers => "providers",
            S::LocalModels => "local_models",
            S::Permissions => "permissions",
            S::Mcp => "mcp",
            S::Keybindings => "keybindings",
            S::Context => "context",
            S::Projects => "projects",
            S::Advanced => "advanced",
            S::About => "about",
        };
        let choices = |cs: &[crate::app::settings::Choice]| -> Vec<Value> {
            cs.iter()
                .map(|c| {
                    let mut o = json!({"value": c.value.json(), "label": c.label});
                    if let Some(d) = c.detail {
                        o["detail"] = json!(d);
                    }
                    o
                })
                .collect()
        };
        let control = |c: Control| match c {
            Control::Toggle { on, off } => {
                json!({"kind": "toggle", "on": on.json(), "off": off.json()})
            }
            Control::Segmented(cs) => json!({"kind": "segmented", "choices": choices(cs)}),
            Control::Picker(cs) => json!({"kind": "picker", "choices": choices(cs)}),
            Control::RadioCards(cs) => json!({"kind": "radio_cards", "choices": choices(cs)}),
            Control::Number { unit, min, max } => {
                json!({"kind": "number", "unit": unit, "min": min, "max": max})
            }
            Control::Port => json!({"kind": "port"}),
            Control::Themes => json!({"kind": "themes"}),
            Control::ThemePicker => json!({"kind": "theme_picker"}),
            Control::Models => json!({"kind": "models"}),
            Control::Rules => json!({"kind": "rules"}),
            Control::Folders => json!({"kind": "folders"}),
            Control::Names => json!({"kind": "names"}),
            Control::Path => json!({"kind": "path"}),
            Control::Fact => json!({"kind": "fact"}),
            Control::Actions => json!({"kind": "actions"}),
        };
        let store = |s: Store| match s {
            Store::Config(k) => json!({"config": k}),
            Store::PrefsTheme => json!("prefs_theme"),
            Store::PrefsShowThinking => json!("prefs_show_thinking"),
            Store::None => json!("none"),
            Store::Unavailable(what) => json!({"unavailable": what}),
        };
        let rows: Vec<Value> = ROWS
            .iter()
            .map(|r| {
                let mut o = json!({
                    "id": r.id,
                    "section": section(r.section),
                    "label": r.label,
                    "control": control(r.control),
                });
                if let Some(g) = r.group {
                    o["group"] = json!(g);
                }
                if let Some(d) = r.detail {
                    o["detail"] = json!(d);
                }
                if let Some(v) = r.default {
                    o["default"] = v.json();
                }
                if EGUI_ONLY.contains(&r.id) {
                    o["egui_only"] = json!(true);
                } else {
                    o["store"] = store(r.store);
                }
                o
            })
            .collect();
        let composites: Vec<Value> = crate::palette::SETTING_COMPOSITES
            .iter()
            .map(|(s, ids)| {
                let at = S::ALL
                    .into_iter()
                    .find(|x| x.title() == s.section.title())
                    .expect("the same sections");
                json!({"section": section(at), "label": s.label, "rows": ids})
            })
            .collect();
        let doc = json!({
            "about": "Every row of the Settings pages that the host does not list (providers, projects, MCP servers) and that is not a shortcut, in page order, as low_view::app::settings::ROWS has them (ui-spec.md 6.4 and 12.7). The macOS app's SettingsCatalog is checked against it; choice labels may differ where 12.4 allows (keys drawn as symbols). egui_only rows have no store here. composites: the palette's settings that are several rows. Written by low_view's settings_rows_json test (LOW_BLESS=1).",
            "rows": rows,
            "composites": composites,
        });
        let mut s = serde_json::to_string_pretty(&doc).unwrap();
        s.push('\n');
        s
    }

    fn palette_json() -> String {
        let mut st = screen(Screen::Palette);
        let mut queries = Vec::new();
        for q in ["", "com", ">th", "/co"] {
            st.model
                .apply(AppAction::Ui(UiAction::Palette(PaletteAction::Query(
                    q.into(),
                ))));
            let r = st.model.palette_results();
            let groups: Vec<Value> = r
                .parts
                .iter()
                .map(|p| {
                    let rows: Vec<Value> = p
                        .rows
                        .iter()
                        .map(|row| match &row.subtitle {
                            Some(s) => json!({"title": row.title, "subtitle": s}),
                            None => json!({"title": row.title}),
                        })
                        .collect();
                    json!({"group": p.group.head(), "rows": rows})
                })
                .collect();
            queries.push(json!({"query": q, "groups": groups, "nothing": r.nothing}));
        }
        let doc = json!({
            "about": "The palette's groups and rows, in order, on the palette mockup screen (low_view::fixtures, Screen::Palette; its bridge form is tests/fixtures/ui/screens/palette.jsonl) for each query of ui-spec.md 12.4 (E9, M9). Written by low_view's palette_json test (LOW_BLESS=1).",
            "queries": queries,
        });
        let mut s = serde_json::to_string_pretty(&doc).unwrap();
        s.push('\n');
        s
    }
}
