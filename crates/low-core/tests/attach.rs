//! Attached files (plan-attachments 4, 5, 10): the store, and the engine sending files by
//! reference.
//!
//! - The store: dedup, metadata off before hashing, forms made once and found again by a
//!   second store over the same folder, text by lines and pages, preview links, removal,
//!   usage and the sweep's rules (what a log names, archived or rewound; what is younger
//!   than `keep_days`).
//! - The engine: a message with files is logged as references (a 5 MB image's line is
//!   under 1 KB) and sent as labels and bodies; a restart sends the same bytes; a model
//!   that does not read images refuses the message; a mention of a PNG attaches it and a
//!   denied one does not; a compaction lists the files and `recall` reads them back; a
//!   missing file is told once; the export lists and copies the files.
//!
//! Fake readers (`support/fake_readers.rs`) stand in for the reader child. A scripted
//! provider in memory, a temporary `LOW_HOME`, no network.

#[path = "support/fake_readers.rs"]
mod fake;

use fake::{Fake, GPS, pdf, png};
use low_core::attach::{StageOpts, Store};
use low_core::config::{AttachConfig, Config, Paths};
use low_core::engine::{self, EngineHandle, Extras};
use low_core::session;
use low_core::wiring::{SessionOptions, Target};
use low_providers::mock::{MockProvider, MockReply};
use low_providers::{CacheProfile, CancellationToken, ChatRequest, EventStream, Provider};
use low_types::{
    BlobId, Command, ContentBlock, Event, FilePart, FileSend, ImageTokens, InputLimits, Message,
    Op, Origin, PermissionMode, ProviderKind, ResultPart, Route,
};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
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
        "low-attach-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    let cwd = root.join("proj");
    std::fs::create_dir_all(&cwd).unwrap();
    let home = root.join("home");
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None);
    Dirs { root, cwd, paths }
}

fn store(d: &Dirs, fake: &Arc<Fake>) -> Arc<Store> {
    Store::open_with(&d.paths, &AttachConfig::default(), fake.clone())
}

async fn stage(store: &Store, path: &Path) -> low_types::StagedFile {
    store
        .stage(path, StageOpts::default(), &|_| {})
        .await
        .unwrap()
}

fn claude_limits() -> InputLimits {
    InputLimits {
        route: Route::Anthropic,
        vision: true,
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

/// The mock, saying what its model takes of files.
pub struct Takes {
    pub inner: Arc<MockProvider>,
    pub limits: InputLimits,
}

#[async_trait::async_trait]
impl Provider for Takes {
    fn id(&self) -> &str {
        "mock"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }
    async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, low_providers::ProviderError> {
        self.inner.list_models().await
    }
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, low_providers::ProviderError> {
        self.inner.stream(req, cancel).await
    }
    fn cache_profile(&self) -> CacheProfile {
        self.inner.cache_profile()
    }
    fn input_limits(&self, _: &str, _: Option<&low_types::Capabilities>) -> InputLimits {
        self.limits.clone()
    }
}

fn target(provider: Arc<dyn Provider>) -> Target {
    Target {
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
    }
}

fn start(
    d: &Dirs,
    provider: Arc<dyn Provider>,
    files: Arc<Store>,
    resume: Option<session::LoadedSession>,
    config: &Config,
) -> EngineHandle {
    let mut opts = SessionOptions::new(d.cwd.clone());
    opts.mode = Some(PermissionMode::Ask);
    let mut cfg =
        low_core::wiring::engine_config(&opts, config, &d.paths, &target(provider), resume)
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

/// Events until `pick` says one is the last wanted.
async fn until(
    rx: &mut mpsc::UnboundedReceiver<Event>,
    pick: impl Fn(&Event) -> bool,
) -> Vec<Event> {
    let mut seen = Vec::new();
    tokio::time::timeout(PATIENCE, async {
        while let Some(e) = rx.recv().await {
            let done = pick(&e);
            seen.push(e);
            if done {
                return;
            }
        }
    })
    .await
    .expect("in time");
    seen
}

fn notices(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Notice { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn log_of(d: &Dirs, id: &str) -> PathBuf {
    d.paths
        .sessions_dir()
        .join(engine::project_key(&d.cwd))
        .join(format!("{id}.jsonl"))
}

fn send(text: &str, files: Vec<FileSend>) -> Op {
    Op::UserMessage {
        text: text.into(),
        images: Vec::new(),
        files,
    }
}

fn texts(m: &Message) -> Vec<String> {
    m.content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// The store

#[tokio::test]
async fn the_store_dedups_and_keeps_its_forms() {
    let d = dirs("store");
    let fake = Fake::new();
    let s = store(&d, &fake);
    // Metadata is cut before hashing: two pictures that differ only there are one blob.
    let mut with_gps = png(800, 600, 2_000, b'x');
    with_gps.extend_from_slice(GPS);
    let plain = png(800, 600, 2_000, b'x');
    std::fs::write(d.cwd.join("a.png"), &with_gps).unwrap();
    std::fs::write(d.cwd.join("b.png"), &plain).unwrap();
    let a = stage(&s, &d.cwd.join("a.png")).await;
    let b = stage(&s, &d.cwd.join("b.png")).await;
    assert_eq!(
        a.blob, b.blob,
        "the stored copy is hashed, after its metadata went"
    );
    assert_eq!(a.bytes, plain.len() as u64);
    assert_eq!((a.facts.width, a.facts.height), (Some(800), Some(600)));
    assert!(a.thumb.as_deref().is_some_and(|t| t.ends_with("thumb.jpg")));
    let blobs = std::fs::read_dir(s.root().join("blobs").join(a.blob.shard()))
        .unwrap()
        .count();
    assert_eq!(blobs, 2, "one blob and its sidecar");
    let meta = s.meta(&a.blob).unwrap();
    assert_eq!((meta.name.as_str(), meta.v), ("a.png", 1));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(s.root()), 0o700);
        let blob = s
            .root()
            .join("blobs")
            .join(a.blob.shard())
            .join(a.blob.as_str());
        assert_eq!(mode(&blob), 0o600);
    }

    // A form is made once; a second store over the same folder finds it.
    let key = low_core::attach::FormKey::Image {
        edge: 400,
        max_bytes: None,
    };
    let jobs = fake.jobs();
    let first = s.form(&a.blob, &key).await.unwrap();
    assert_eq!(fake.jobs(), jobs + 1);
    let again = s.form(&a.blob, &key).await.unwrap();
    assert_eq!(first, again);
    let fake2 = Fake::new();
    let s2 = store(&d, &fake2);
    assert_eq!(s2.form(&a.blob, &key).await.unwrap(), first);
    assert_eq!(fake2.jobs(), 0, "found on disk, not made again");

    // Text by lines; a PDF's text by pages.
    let notes: String = (1..=10).map(|i| format!("line {i}\n")).collect();
    std::fs::write(d.cwd.join("notes.md"), &notes).unwrap();
    let t = stage(&s, &d.cwd.join("notes.md")).await;
    assert_eq!(t.media_type, "text/markdown");
    assert_eq!(t.facts.lines, Some(10));
    let part = FilePart {
        pages: None,
        lines: Some([3, 4]),
    };
    let got = s.text(&t.blob, Some(&part)).unwrap();
    assert_eq!(
        (got.text.as_str(), got.from, got.to, got.of),
        ("line 3\nline 4", 3, 4, 10)
    );
    std::fs::write(d.cwd.join("r.pdf"), pdf(&["one", "two", "three"])).unwrap();
    let p = stage(&s, &d.cwd.join("r.pdf")).await;
    assert_eq!(p.facts.pages, Some(3));
    let pages = FilePart {
        pages: Some([2, 3]),
        lines: None,
    };
    let got = s.text(&p.blob, Some(&pages)).unwrap();
    assert_eq!(got.text, "--- page 2 ---\ntwo\n--- page 3 ---\nthree");
    assert_eq!((got.from, got.to, got.of), (2, 3, 3));

    // A preview link under the file's own name, cleaned.
    let link = s.preview_link(&p.blob, "../report\u{202e}.pdf").unwrap();
    assert_eq!(link.file_name().unwrap(), "report.pdf");
    assert_eq!(std::fs::read(&link).unwrap(), pdf(&["one", "two", "three"]));

    // Refusals: a folder, a file over the cap, one that is not there.
    let folder = s
        .stage(&d.cwd, StageOpts::default(), &|_| {})
        .await
        .unwrap_err();
    assert_eq!(
        folder,
        "LOW attaches files. Mention a folder with @ instead."
    );
    let small = Store::open_with(
        &d.paths,
        &AttachConfig {
            max_file_mb: 0,
            ..AttachConfig::default()
        },
        fake.clone(),
    );
    let big = small
        .stage(&d.cwd.join("r.pdf"), StageOpts::default(), &|_| {})
        .await
        .unwrap_err();
    assert!(big.starts_with("r.pdf is "), "{big}");
    let gone = s
        .stage(&d.cwd.join("nope.png"), StageOpts::default(), &|_| {})
        .await
        .unwrap_err();
    assert_eq!(gone, "nope.png was not found.");

    // A paste is LOW's own copy: moved in, then gone from where it was.
    let paste = d.cwd.join("paste-1.png");
    std::fs::write(&paste, png(10, 10, 100, b'p')).unwrap();
    let opts = StageOpts {
        name: Some("Pasted image".into()),
        temp: true,
        source: Some("paste".into()),
    };
    let pasted = s.stage(&paste, opts, &|_| {}).await.unwrap();
    assert_eq!(pasted.name, "Pasted image");
    assert!(!paste.exists());
}

#[tokio::test]
async fn removal_usage_and_the_sweep_keep_what_logs_name() {
    let d = dirs("sweep");
    let fake = Fake::new();
    let s = store(&d, &fake);
    let mut blobs = Vec::new();
    for (i, name) in ["live.md", "archived.md", "young.md", "old.md"]
        .iter()
        .enumerate()
    {
        std::fs::write(d.cwd.join(name), format!("file {i}\n")).unwrap();
        blobs.push(stage(&s, &d.cwd.join(name)).await.blob);
    }
    let [live, archived, young, old] = [&blobs[0], &blobs[1], &blobs[2], &blobs[3]];
    // A session log names one; an archived one (another folder) and a rewound line name
    // another: the log is append-only, so a rewind still names its files.
    let project = d.paths.sessions_dir().join("proj-x");
    std::fs::create_dir_all(project.join("archive")).unwrap();
    std::fs::write(
        project.join("s1.jsonl"),
        format!(
            "{{\"t\":\"item\",\"item\":{{\"message\":{{\"content\":[{{\"type\":\"file\",\"blob\":\"{live}\"}}]}}}}}}\n{{\"t\":\"rewind\",\"to\":3}}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        project.join("archive").join("s0.jsonl"),
        format!("{{\"type\":\"file\",\"blob\":\"{archived}\"}}\n"),
    )
    .unwrap();
    let named = low_core::attach::live_blobs(&d.paths);
    assert_eq!(named, HashSet::from([live.clone(), archived.clone()]));

    // Three unused files are old enough; one of them is younger than `keep_days`.
    let blob_file = |b: &BlobId| s.root().join("blobs").join(b.shard()).join(b.as_str());
    let long_ago = SystemTime::now() - Duration::from_secs(8 * 24 * 60 * 60);
    for b in [live, archived, old] {
        std::fs::File::options()
            .append(true)
            .open(blob_file(b))
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
    }
    let usage = s.usage(&named);
    assert_eq!((usage.files, usage.unused_files), (4, 2));
    let swept = s.sweep(&named);
    assert_eq!(swept.removed, 1);
    assert!(swept.bytes > 0);
    assert!(s.meta(old).is_none(), "old and unused: gone");
    assert!(s.meta(young).is_some(), "younger than keep_days: kept");
    assert!(s.meta(live).is_some() && s.meta(archived).is_some());

    // Remove: gone, and marked so a log that names it reads `removed`, not `missing`.
    s.remove(young).unwrap();
    assert!(s.meta(young).is_none() && s.is_removed(young));
    assert!(!s.is_removed(old), "swept, not removed by the user");
}

// ---------------------------------------------------------------------------------------
// The engine

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_are_logged_by_reference_sent_expanded_and_the_same_after_a_restart() {
    let d = dirs("send");
    let fake = Fake::new();
    let s = store(&d, &fake);
    let big = png(4_000, 3_000, 5 * 1024 * 1024, 0);
    std::fs::write(d.cwd.join("photo.png"), &big).unwrap();
    std::fs::write(d.cwd.join("notes.md"), "alpha\nbravo\n").unwrap();
    let photo = stage(&s, &d.cwd.join("photo.png")).await;
    let notes = stage(&s, &d.cwd.join("notes.md")).await;

    let mock = Arc::new(MockProvider::new([MockReply::text("seen")]));
    let provider = Arc::new(Takes {
        inner: mock.clone(),
        limits: claude_limits(),
    });
    let handle = start(&d, provider, s.clone(), None, &Config::default());
    let (snap, mut rx) = handle.attach().await.unwrap();
    assert_eq!(snap.inputs, Some(claude_limits()), "frontends plan from it");
    handle.send(send(
        "what is this?",
        vec![
            FileSend::auto(photo.blob.clone()),
            FileSend::auto(notes.blob.clone()),
        ],
    ));
    let events = turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;

    // The item holds references; its count is the plans' (1,500 for the image).
    let item = events
        .iter()
        .find_map(|e| match e {
            Event::ItemCommitted(i) if i.origin == Origin::User => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    let files: Vec<_> = item
        .message
        .content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::File(f) => Some((f.n, f.name.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(files, [(1, "photo.png".into()), (2, "notes.md".into())]);
    assert!(item.tokens.n >= 1_500, "{:?}", item.tokens);
    let meter = events.iter().rev().find_map(|e| match e {
        Event::Context(m) => Some(m.clone()),
        _ => None,
    });
    let meter = meter.unwrap();
    assert!(meter.by.files >= 1_500, "{:?}", meter.by);
    assert!(meter.files_bytes > 0);

    // The log line of the message is small, for a 5 MB picture.
    let log = log_of(&d, &snap.session.id.0);
    let raw = std::fs::read_to_string(&log).unwrap();
    let line = raw
        .lines()
        .find(|l| l.contains("\"type\":\"file\""))
        .unwrap();
    assert!(line.len() < 1024, "{} bytes: {line}", line.len());
    assert!(!raw.contains("iVBOR"), "no file content in the log");

    // The request: each file's label, then its body, then the text.
    let first = mock.requests.lock().unwrap()[0].clone();
    let m = first.messages.last().unwrap();
    let kinds: Vec<&str> = m
        .content
        .iter()
        .map(|b| match b {
            ContentBlock::Text { .. } => "text",
            ContentBlock::Media { .. } => "media",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["text", "media", "text", "text", "text"]);
    let t = texts(m);
    assert!(t[0].starts_with("[#1.f1] photo.png"), "{t:?}");
    assert!(t[1].starts_with("[#1.f2] notes.md"), "{t:?}");
    assert_eq!(t[2], "<file>\nalpha\nbravo\n</file>");
    assert_eq!(t[3], "what is this?");
    let ContentBlock::Media {
        media_type, data, ..
    } = &m.content[1]
    else {
        unreachable!()
    };
    assert_eq!(media_type, "image/png");
    assert!(
        data.len() < 200,
        "the downscaled form, not the 5 MB original"
    );

    // A restart: a new store over the same folder, the session resumed. Its first request
    // sends the earlier messages byte for byte, with no reader run again.
    let fake2 = Fake::new();
    let s2 = store(&d, &fake2);
    let mock2 = Arc::new(MockProvider::new([MockReply::text("again")]));
    let provider2 = Arc::new(Takes {
        inner: mock2.clone(),
        limits: claude_limits(),
    });
    let loaded = session::load(&log).unwrap();
    let handle = start(&d, provider2, s2, Some(loaded), &Config::default());
    let (_, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("and now?"));
    turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    let resumed = mock2.requests.lock().unwrap()[0].clone();
    let before = serde_json::to_string(&first.messages[..]).unwrap();
    let after = serde_json::to_string(&resumed.messages[..first.messages.len()]).unwrap();
    assert_eq!(before, after, "the same bytes after a restart");
    assert_eq!(fake2.jobs(), 0, "every form was on disk");

    // The export lists the files under their message and copies them.
    let loaded = session::load(&log).unwrap();
    let md = session::export_markdown(&loaded);
    assert!(
        md.contains("## You\n\nwhat is this?\n\nAttached: photo.png ("),
        "{md}"
    );
    assert!(md.contains("Attached: notes.md ("), "{md}");
    let out = d.root.join("export");
    let (written, gone) = session::export_files(&loaded, &s, &out).unwrap();
    assert!(gone.is_empty());
    let names: Vec<String> = written
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["1-1-photo.png", "1-2-notes.md"]);
    assert_eq!(std::fs::read(out.join("1-1-photo.png")).unwrap(), big);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_that_reads_no_images_refuses_the_message_and_says_why() {
    let d = dirs("refuse");
    let fake = Fake::new();
    let s = store(&d, &fake);
    std::fs::write(d.cwd.join("shot.png"), png(100, 100, 300, 1)).unwrap();
    let shot = stage(&s, &d.cwd.join("shot.png")).await;
    let mock = Arc::new(MockProvider::new([MockReply::text("never")]));
    let provider = Arc::new(Takes {
        inner: mock.clone(),
        limits: InputLimits::text_only(),
    });
    let handle = start(&d, provider, s, None, &Config::default());
    let (_, mut rx) = handle.attach().await.unwrap();
    handle.send(send("look", vec![FileSend::auto(shot.blob)]));
    let events = turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    assert_eq!(
        notices(&events),
        ["shot.png: mock-model does not read images. The message was not sent."]
    );
    // The refusal ends the turn it never started, so a headless caller knows.
    assert!(matches!(
        events.last(),
        Some(Event::TurnFinished { reason: low_types::StopReason::Other { detail }, .. })
            if detail == engine::FILES_REFUSED
    ));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::TurnStarted { .. }))
    );
    assert!(mock.requests.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mention_of_a_png_attaches_it_and_a_denied_one_does_not() {
    let d = dirs("mention");
    let fake = Fake::new();
    let s = store(&d, &fake);
    std::fs::write(d.cwd.join("chart.png"), png(300, 200, 500, 2)).unwrap();
    std::fs::write(d.cwd.join("secret.png"), png(300, 200, 500, 3)).unwrap();
    std::fs::write(d.cwd.join("a.txt"), "alpha\n").unwrap();
    let mock = Arc::new(MockProvider::new([MockReply::text("ok")]));
    let provider = Arc::new(Takes {
        inner: mock.clone(),
        limits: claude_limits(),
    });
    let mut config = Config::default();
    config.permissions.deny = vec!["read(**/secret.png)".into()];
    let handle = start(&d, provider, s, None, &config);
    let (_, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("compare @chart.png with @secret.png and @a.txt"));
    let events = turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    let said = notices(&events);
    assert!(said.contains(&"Attached chart.png".to_string()), "{said:?}");
    assert!(
        said.iter()
            .any(|n| n.starts_with("not attaching @secret.png: blocked by the rule")),
        "{said:?}"
    );
    let req = mock.requests.lock().unwrap()[0].clone();
    let m = req.messages.last().unwrap();
    let t = texts(m);
    assert!(t[0].starts_with("[#1.f1] chart.png"), "{t:?}");
    assert!(matches!(m.content[1], ContentBlock::Media { .. }));
    // A text file is still a mention: its lines in the message.
    assert!(t.last().unwrap().contains("<file path=\"a.txt\">"), "{t:?}");
    assert_eq!(fake.jobs(), 1, "only chart.png was read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_lists_the_files_and_recall_reads_them_back() {
    let d = dirs("compact");
    let fake = Fake::new();
    let s = store(&d, &fake);
    std::fs::write(d.cwd.join("r.pdf"), pdf(&["one", "two", "three"])).unwrap();
    std::fs::write(d.cwd.join("shot.png"), png(64, 64, 200, 4)).unwrap();
    let report = stage(&s, &d.cwd.join("r.pdf")).await;
    let shot = stage(&s, &d.cwd.join("shot.png")).await;
    let call = |id: &str, input: serde_json::Value| MockReply::tool(id, "recall", input);
    let mock = Arc::new(MockProvider::new([
        MockReply::text("read both"),
        MockReply::text(
            "## Goal\nRead the report and the picture, then answer questions about them.",
        ),
        call("c1", json!({"ref": "#1.f1:p2"})),
        call("c2", json!({"ref": "#1.f2"})),
        call("c3", json!({"ref": "#1.f1", "lines": "5-6"})),
        MockReply::text("done"),
    ]));
    let provider = Arc::new(Takes {
        inner: mock.clone(),
        limits: claude_limits(),
    });
    let handle = start(&d, provider, s, None, &Config::default());
    let (_, mut rx) = handle.attach().await.unwrap();
    handle.send(send(
        "read these",
        vec![FileSend::auto(report.blob), FileSend::auto(shot.blob)],
    ));
    turn(&mut rx).await;
    handle.send(Op::Command {
        command: Command::Compact,
    });
    let compacted = until(&mut rx, |e| matches!(e, Event::CompactionFinished { .. })).await;
    let said = notices(&compacted);
    assert!(
        said.iter()
            .any(|n| n
                .ends_with("2 files are no longer sent; LOW reads them again when it needs to.")),
        "{said:?}"
    );
    handle.send(Op::user("what does page 2 say?"));
    turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;

    let reqs = mock.requests.lock().unwrap().clone();
    // The PDF went whole the first time; the summary request still had it.
    assert!(matches!(
        reqs[0].messages[0].content[1],
        ContentBlock::Media { ref media_type, .. } if media_type == "application/pdf"
    ));
    let instruction = reqs[1].messages.last().unwrap().text();
    assert!(instruction.contains("#6.f1"), "{instruction}");
    // After it: the manifest, written by LOW, and no file sent.
    let after = &reqs[2];
    let summary = after.messages[0].text();
    assert!(
        summary.contains(
            "Files attached earlier are not sent again. Read one with recall:\n[#1.f1] r.pdf"
        ),
        "{summary}"
    );
    assert!(summary.contains("[#1.f2] shot.png"), "{summary}");
    assert!(
        !after
            .messages
            .iter()
            .flat_map(|m| &m.content)
            .any(|b| matches!(b, ContentBlock::Media { .. }))
    );
    // `recall` of a page, of the image and of lines.
    let results: Vec<Vec<ResultPart>> = reqs[5]
        .messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|b| match b {
            ContentBlock::ToolResult { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect();
    let text_of = |parts: &[ResultPart]| -> String {
        parts
            .iter()
            .filter_map(|p| match p {
                ResultPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(results.len(), 3);
    let page = text_of(&results[0]);
    assert!(
        page.contains("[#1.f1:p2] r.pdf, parts 2 to 2 of 3\n--- page 2 ---\ntwo"),
        "{page}"
    );
    assert!(!page.contains("three"), "{page}");
    assert!(
        matches!(results[1].last(), Some(ResultPart::Image { media_type, .. }) if media_type == "image/png"),
        "{:?}",
        results[1]
    );
    let lines = text_of(&results[2]);
    assert!(
        lines.contains("lines 5 to 6 of 6\n--- page 3 ---\nthree"),
        "{lines}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_gone_from_the_store_is_told_once_and_the_model_reads_its_label() {
    let d = dirs("gone");
    let fake = Fake::new();
    let s = store(&d, &fake);
    std::fs::write(d.cwd.join("notes.md"), "alpha\n").unwrap();
    let notes = stage(&s, &d.cwd.join("notes.md")).await;
    let mock = Arc::new(MockProvider::new([
        MockReply::text("one"),
        MockReply::text("two"),
        MockReply::text("three"),
    ]));
    let provider = Arc::new(Takes {
        inner: mock.clone(),
        limits: claude_limits(),
    });
    let handle = start(&d, provider, s.clone(), None, &Config::default());
    let (_, mut rx) = handle.attach().await.unwrap();
    handle.send(send("read", vec![FileSend::auto(notes.blob.clone())]));
    turn(&mut rx).await;
    // Gone from this computer: the blob and its sidecar deleted behind LOW's back.
    let shard = s.root().join("blobs").join(notes.blob.shard());
    std::fs::remove_file(shard.join(notes.blob.as_str())).unwrap();
    let mut events = Vec::new();
    handle.send(Op::user("again"));
    events.extend(turn(&mut rx).await);
    handle.send(Op::user("and again"));
    events.extend(turn(&mut rx).await);
    handle.send(Op::Shutdown);
    handle.closed().await;
    let said: Vec<String> = notices(&events)
        .into_iter()
        .filter(|n| n.contains("no longer on this computer"))
        .collect();
    assert_eq!(
        said,
        ["notes.md is no longer on this computer; LOW told the model it is missing."]
    );
    let reqs = mock.requests.lock().unwrap().clone();
    let t = texts(&reqs[1].messages[0]);
    assert!(t[0].starts_with("[#1.f1] notes.md"), "{t:?}");
    assert_eq!(t[1], "read", "no body: the file is not there");
}

/// The plan route refuses a PDF part for a model (`responses::INPUT_FILE_REFUSED`) and
/// then says the model takes no PDFs: the engine asks `input_limits` again and sends the
/// turn once more, with the PDF as text, telling the user calmly.
struct RefusesPdf {
    inner: Arc<MockProvider>,
    refused: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl Provider for RefusesPdf {
    fn id(&self) -> &str {
        "mock"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }
    async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, low_providers::ProviderError> {
        self.inner.list_models().await
    }
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, low_providers::ProviderError> {
        use std::sync::atomic::Ordering;
        let pdf = req.messages.iter().flat_map(|m| &m.content).any(|b| {
            matches!(b, ContentBlock::Media { media_type, .. } if media_type == "application/pdf")
        });
        if pdf && !self.refused.swap(true, Ordering::SeqCst) {
            return Err(low_providers::ProviderError::Http {
                status: 400,
                body: low_providers::responses::INPUT_FILE_REFUSED.into(),
                retry_after: None,
            });
        }
        self.inner.stream(req, cancel).await
    }
    fn cache_profile(&self) -> CacheProfile {
        self.inner.cache_profile()
    }
    fn input_limits(&self, model: &str, caps: Option<&low_types::Capabilities>) -> InputLimits {
        let mut l = self.inner.input_limits(model, caps);
        l.pdf = !self.refused.load(std::sync::atomic::Ordering::SeqCst);
        l
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_pdf_part_is_sent_again_as_text_once() {
    let d = dirs("refused-pdf");
    let fake = Fake::new();
    let s = store(&d, &fake);
    std::fs::write(d.cwd.join("r.pdf"), pdf(&["one", "two"])).unwrap();
    let report = stage(&s, &d.cwd.join("r.pdf")).await;
    let mock =
        Arc::new(MockProvider::new([MockReply::text("read it")]).with_inputs(claude_limits()));
    let provider = Arc::new(RefusesPdf {
        inner: mock.clone(),
        refused: Default::default(),
    });
    let handle = start(&d, provider, s, None, &Config::default());
    let (_, mut rx) = handle.attach().await.unwrap();
    handle.send(send("summarise", vec![FileSend::auto(report.blob)]));
    let events = turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    let said = notices(&events);
    assert!(
        said.contains(
            &"mock-model did not take a PDF on this route; LOW sends PDFs as text from now on."
                .to_string()
        ),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|n| n.contains("Send the message again")),
        "{said:?}"
    );
    let reqs = mock.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1, "the refused request never reached the mock");
    let t = texts(reqs[0].messages.last().unwrap());
    assert!(t[0].starts_with("[#1.f1] r.pdf"), "{t:?}");
    assert_eq!(
        t[1],
        "<file>\n--- page 1 ---\none\n--- page 2 ---\ntwo\n</file>"
    );
    assert!(matches!(events.last(), Some(Event::TurnFinished { .. })));
}

/// Hands the session another model ([`engine::ModelSource::switch`]).
struct Models {
    swaps: Vec<engine::ModelSwap>,
}

#[async_trait::async_trait]
impl engine::ModelSource for Models {
    async fn ready(
        &self,
        _model: &low_types::ModelRef,
        _progress: &(dyn Fn(low_types::ServerEvent) + Send + Sync),
        _cancel: &CancellationToken,
    ) -> Result<Option<engine::ModelFacts>, String> {
        Ok(None)
    }

    async fn switch(
        &self,
        _from: &low_types::ModelRef,
        to: &low_types::ModelRef,
    ) -> Result<engine::ModelSwap, String> {
        self.swaps
            .iter()
            .find(|s| s.model_ref == *to)
            .cloned()
            .ok_or_else(|| format!("{to} is not known"))
    }
}

fn swap(provider: Arc<dyn Provider>, to: &low_types::ModelRef) -> engine::ModelSwap {
    engine::ModelSwap {
        provider,
        model: to.model.clone(),
        model_ref: to.clone(),
        kind: ProviderKind::Mock,
        window: 200_000,
        thinking: None,
        sampling: Default::default(),
        read_tps: None,
        strict_history: false,
        server: None,
        pricing: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_change_sends_the_files_for_the_new_model_and_says_so() {
    let d = dirs("switch");
    let fake = Fake::new();
    let s = store(&d, &fake);
    std::fs::write(d.cwd.join("shot.png"), png(300, 200, 400, 5)).unwrap();
    std::fs::write(d.cwd.join("r.pdf"), pdf(&["one"])).unwrap();
    let shot = stage(&s, &d.cwd.join("shot.png")).await;
    let report = stage(&s, &d.cwd.join("r.pdf")).await;
    let a = Arc::new(MockProvider::new([MockReply::text("seen")]).with_inputs(claude_limits()));
    let b = Arc::new(
        MockProvider::new([MockReply::text("text only")]).with_inputs(InputLimits::text_only()),
    );
    let c = Arc::new(MockProvider::new([MockReply::text("back")]).with_inputs(claude_limits()));
    let bonsai = low_types::ModelRef::new("mock", "bonsai");
    let back = low_types::ModelRef::new("mock", "mock-model");
    let models: Arc<dyn engine::ModelSource> = Arc::new(Models {
        swaps: vec![swap(b.clone(), &bonsai), swap(c.clone(), &back)],
    });
    let mut opts = SessionOptions::new(d.cwd.clone());
    opts.mode = Some(PermissionMode::Ask);
    let mut cfg = low_core::wiring::engine_config(
        &opts,
        &Config::default(),
        &d.paths,
        &target(a.clone()),
        None,
    )
    .unwrap();
    cfg.headless = true;
    let handle = engine::spawn_with(
        cfg,
        Extras {
            files: Some(s),
            models: Some(models),
            ..Default::default()
        },
    );
    let (_, mut rx) = handle.attach().await.unwrap();
    handle.send(send(
        "look",
        vec![FileSend::auto(shot.blob), FileSend::auto(report.blob)],
    ));
    turn(&mut rx).await;
    let switched =
        |e: &Event| matches!(e, Event::Notice { text, .. } if text.starts_with("Switched to"));
    handle.send(Op::SetModel {
        model: bonsai.clone(),
    });
    let events = until(&mut rx, switched).await;
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ModelChanged { inputs: Some(l), .. } if *l == InputLimits::text_only()
    )));
    let said = notices(&events);
    assert!(
        said.last().unwrap().ends_with(
            " It does not read images: 1 image in this chat is left out. r.pdf is now sent as text."
        ),
        "{said:?}"
    );
    handle.send(Op::user("and now?"));
    turn(&mut rx).await;
    handle.send(Op::SetModel { model: back });
    until(&mut rx, switched).await;
    handle.send(Op::user("once more"));
    turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;

    // On bonsai: the image is its label alone, the PDF its text.
    let on_b = b.requests.lock().unwrap()[0].clone();
    let m = &on_b.messages[0];
    assert!(
        !m.content
            .iter()
            .any(|b| matches!(b, ContentBlock::Media { .. }))
    );
    let t = texts(m);
    assert!(t[0].starts_with("[#1.f1] shot.png"), "{t:?}");
    assert!(
        t[0].contains("bonsai"),
        "the label says who leaves it out: {t:?}"
    );
    assert!(t[1].starts_with("[#1.f2] r.pdf"), "{t:?}");
    assert_eq!(t[2], "<file>\n--- page 1 ---\none\n</file>");
    // Back on a model that reads both: the native forms, from the store.
    let on_c = c.requests.lock().unwrap()[0].clone();
    let media = on_c.messages[0]
        .content
        .iter()
        .filter(|b| matches!(b, ContentBlock::Media { .. }))
        .count();
    assert_eq!(media, 2);
}

/// The real readers, for what the host does itself: a text file is sniffed and decoded in
/// this process, with no reader child (plan-attachments 9.2), and a folder is refused.
#[tokio::test]
async fn the_real_readers_stage_a_text_file_in_process() {
    let d = dirs("real");
    let s = Store::open(&d.paths, &AttachConfig::default());
    std::fs::write(d.cwd.join("notes.md"), "# Notes\r\nalpha\r\n").unwrap();
    let t = stage(&s, &d.cwd.join("notes.md")).await;
    assert_eq!(t.kind, low_types::FileKind::Text);
    assert_eq!(t.facts.lines, Some(2));
    assert_eq!(s.text(&t.blob, None).unwrap().text, "# Notes\nalpha");
    let folder = s
        .stage(&d.cwd, StageOpts::default(), &|_| {})
        .await
        .unwrap_err();
    assert_eq!(
        folder,
        "LOW attaches files. Mention a folder with @ instead."
    );
}
