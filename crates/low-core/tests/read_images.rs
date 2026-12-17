//! `read` of an image file: on a model that reads images the result carries the image
//! itself, made smaller to the route's edge as an attached image is; on one that does not,
//! a line that says so. The image survives a resume, and a model that reads no images is
//! sent a line in its place.
//!
//! Fake readers (`support/fake_readers.rs`) stand in for the reader child. The scripted
//! mock, a temporary `LOW_HOME`, no network.

#[path = "support/fake_readers.rs"]
mod fake;

use base64::Engine as _;
use fake::{Fake, png};
use low_core::attach::Store;
use low_core::config::{AttachConfig, Config, Paths};
use low_core::engine::{self, EngineHandle, Extras};
use low_core::session;
use low_core::wiring::{SessionOptions, Target};
use low_providers::mock::{MockProvider, MockReply};
use low_providers::{ChatRequest, Provider};
use low_types::{
    ContentBlock, Event, ImageTokens, InputLimits, Op, PermissionMode, ProviderKind, ResultPart,
    Route,
};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

const PATIENCE: Duration = Duration::from_secs(30);

struct Dirs {
    root: PathBuf,
    cwd: PathBuf,
    paths: Paths,
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn dirs(tag: &str) -> Dirs {
    let root = std::env::temp_dir().join(format!(
        "low-read-images-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    let cwd = root.join("proj");
    std::fs::create_dir_all(&cwd).unwrap();
    let home = root.join("home");
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None);
    Dirs { root, cwd, paths }
}

fn limits(vision: bool) -> InputLimits {
    InputLimits {
        route: Route::Anthropic,
        vision,
        pdf: true,
        image_types: vec!["image/png".into(), "image/jpeg".into()],
        image_edge: 1_568,
        image_max_bytes: 5 * 1024 * 1024,
        image_tokens: ImageTokens::Patch {
            px: 28,
            max_tokens: 1_568,
            times_1000: 1_000,
        },
        max_images: 100,
        pdf_max_pages: 100,
        pdf_max_bytes: 32 * 1024 * 1024,
        pdf_page_tokens: 1_568,
        pdf_detail: false,
        files_room: None,
    }
}

fn start(
    d: &Dirs,
    mock: Arc<MockProvider>,
    files: Arc<Store>,
    resume: Option<session::LoadedSession>,
) -> EngineHandle {
    let mut opts = SessionOptions::new(d.cwd.clone());
    opts.mode = Some(PermissionMode::Ask);
    let provider: Arc<dyn Provider> = mock;
    let target = Target {
        provider,
        model: "mock-model".into(),
        kind: ProviderKind::Mock,
        label: "mock/mock-model".into(),
        thinking: None,
        sampling: Default::default(),
        window: 200_000,
        read_tps: None,
        server: None,
        owned_server: None,
        pricing: None,
    };
    let mut cfg =
        low_core::wiring::engine_config(&opts, &Config::default(), &d.paths, &target, resume)
            .unwrap();
    cfg.headless = true;
    engine::spawn_with(
        cfg,
        Extras {
            files: Some(files),
            ..Default::default()
        },
    )
}

async fn turn(rx: &mut mpsc::UnboundedReceiver<Event>) -> Vec<Event> {
    let mut seen = Vec::new();
    tokio::time::timeout(PATIENCE, async {
        while let Some(e) = rx.recv().await {
            let done = matches!(e, Event::TurnFinished { .. });
            seen.push(e);
            if done {
                return;
            }
        }
        panic!("the engine stopped before the turn ended");
    })
    .await
    .expect("the turn ends in time");
    seen
}

/// The parts of the result of call `id` in `req`, and whether it is an error.
fn result_of(req: &ChatRequest, id: &str) -> (Vec<ResultPart>, bool) {
    req.messages
        .iter()
        .flat_map(|m| &m.content)
        .find_map(|b| match b {
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } if tool_use_id == id => Some((content.clone(), *is_error)),
            _ => None,
        })
        .expect("the call has its result")
}

fn texts(parts: &[ResultPart]) -> String {
    low_types::result_text(parts)
}

fn image_of(parts: &[ResultPart]) -> Option<(String, Vec<u8>)> {
    parts.iter().find_map(|p| match p {
        ResultPart::Image { media_type, data } => Some((
            media_type.clone(),
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap(),
        )),
        _ => None,
    })
}

/// One message whose model reads `name`, then answers.
async fn read_once(
    d: &Dirs,
    store: Arc<Store>,
    vision: bool,
    name: &str,
) -> (Arc<MockProvider>, String) {
    let mock = Arc::new(
        MockProvider::new([
            MockReply::tool("r1", "read", json!({ "path": name })),
            MockReply::text("Looked at it."),
        ])
        .with_inputs(limits(vision)),
    );
    let handle = start(d, mock.clone(), store, None);
    let (snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("look at the picture"));
    turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    (mock, snap.session.id.0.clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_image_is_the_image_on_a_vision_model_and_a_line_on_one_without() {
    let d = dirs("vision");
    std::fs::write(d.cwd.join("shot.png"), png(800, 600, 4_000, b'x')).unwrap();
    let fake = Fake::new();
    let store = Store::open_with(&d.paths, &AttachConfig::default(), fake.clone());

    let (mock, _) = read_once(&d, store.clone(), true, "shot.png").await;
    let second = mock.requests.lock().unwrap()[1].clone();
    let (parts, is_error) = result_of(&second, "r1");
    assert!(!is_error);
    let said = texts(&parts);
    assert!(
        said.contains("shot.png: image (4000 bytes, 800\u{d7}600)."),
        "{said}"
    );
    let (media_type, bytes) = image_of(&parts).expect("the image itself");
    assert_eq!(media_type, "image/png");
    assert_eq!(bytes.len(), 4_000, "small enough: the file as it is");

    let (mock, _) = read_once(&d, store, false, "shot.png").await;
    let second = mock.requests.lock().unwrap()[1].clone();
    let (parts, is_error) = result_of(&second, "r1");
    assert!(!is_error);
    assert!(image_of(&parts).is_none());
    let said = texts(&parts);
    assert!(
        said.contains("shot.png is an image (4000 bytes). mock-model does not read images"),
        "{said}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_large_image_is_made_smaller_and_one_too_large_is_refused_with_why() {
    let d = dirs("large");
    std::fs::write(d.cwd.join("poster.png"), png(6_000, 4_000, 200_000, b'x')).unwrap();
    let fake = Fake::new();
    let store = Store::open_with(&d.paths, &AttachConfig::default(), fake.clone());
    let (mock, _) = read_once(&d, store, true, "poster.png").await;
    let second = mock.requests.lock().unwrap()[1].clone();
    let (parts, _) = result_of(&second, "r1");
    // As the route sees it: within its edge and its token budget for one image.
    let said = texts(&parts);
    assert!(
        said.contains("6000\u{d7}4000, shown at 1344\u{d7}896"),
        "{said}"
    );
    let (_, bytes) = image_of(&parts).expect("the smaller copy");
    // The fake reader writes the size it made into the copy's header.
    let size = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
    assert!(size(16).max(size(20)) <= 1_568, "{}x{}", size(16), size(20));

    // Over the store's limit for one file: not shown, and the result says why.
    let d = dirs("too-large");
    std::fs::write(
        d.cwd.join("scan.png"),
        png(9_000, 9_000, 2 * 1024 * 1024, b'x'),
    )
    .unwrap();
    let small = AttachConfig {
        max_file_mb: 1,
        ..AttachConfig::default()
    };
    let store = Store::open_with(&d.paths, &small, Fake::new());
    let (mock, _) = read_once(&d, store, true, "scan.png").await;
    let second = mock.requests.lock().unwrap()[1].clone();
    let (parts, is_error) = result_of(&second, "r1");
    assert!(is_error);
    assert!(image_of(&parts).is_none());
    let said = texts(&parts);
    assert!(said.contains("scan.png cannot be shown:"), "{said}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_image_survives_a_resume_and_a_model_without_images_gets_a_line() {
    let d = dirs("resume");
    std::fs::write(d.cwd.join("shot.png"), png(800, 600, 4_000, b'x')).unwrap();
    let fake = Fake::new();
    let store = Store::open_with(&d.paths, &AttachConfig::default(), fake.clone());
    let (_, id) = read_once(&d, store.clone(), true, "shot.png").await;
    let log = d
        .paths
        .sessions_dir()
        .join(engine::project_key(&d.cwd))
        .join(format!("{id}.jsonl"));

    // Resumed on a model that reads images: the image is sent again as it was.
    let mock =
        Arc::new(MockProvider::new([MockReply::text("Still there.")]).with_inputs(limits(true)));
    let handle = start(
        &d,
        mock.clone(),
        store.clone(),
        Some(session::load(&log).unwrap()),
    );
    let (_snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("and now?"));
    turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    let req = mock.requests.lock().unwrap()[0].clone();
    assert!(image_of(&result_of(&req, "r1").0).is_some());

    // Resumed on one that reads none: a line in the image's place, the request whole.
    let mock =
        Arc::new(MockProvider::new([MockReply::text("Text only.")]).with_inputs(limits(false)));
    let handle = start(&d, mock.clone(), store, Some(session::load(&log).unwrap()));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("and now?"));
    let events = turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::TurnFinished { reason, .. } if *reason == low_types::StopReason::EndTurn))
    );
    let req = mock.requests.lock().unwrap()[0].clone();
    let (parts, _) = result_of(&req, "r1");
    assert!(image_of(&parts).is_none());
    assert!(
        texts(&parts).contains("[An image was here; mock-model does not read images.]"),
        "{parts:?}"
    );
}
