//! Links to local files in an answer, and reference chips: a click opens the file with the
//! system's default application for it (never the web browser), found in the session's
//! folder. The opener is a recorder here, so nothing is launched. Run with
//! `cargo test -p low-app --no-default-features --test file_links`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::session_ui::{Opener, SessionRequest};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    ContentBlock, ContextMeter, Event, ItemId, Message, ModelRef, Op, Origin, PermissionMode,
    Role as MsgRole, SessionId, SessionInfo, SessionStats, Snapshot, TokenCount, TranscriptItem,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
    }
}

/// The paths an [`Opener`] was asked to open.
type Opened = Arc<Mutex<Vec<PathBuf>>>;

/// An opener that records what it is asked to open, with `home` as the home folder.
fn recording(home: Option<PathBuf>) -> (Opener, Opened) {
    let opened = Opened::default();
    let log = opened.clone();
    let opener = Opener {
        open: Arc::new(move |p: &Path| {
            log.lock().unwrap().push(p.to_path_buf());
            Ok(())
        }),
        home,
    };
    (opener, opened)
}

/// A folder of its own for each caller (tests run at once), named `tag`.
fn tmp(tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let d = std::env::temp_dir()
        .join(format!("low-app-file-links-{}-{n}", std::process::id()))
        .join(tag);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(dir: &Path, path: &str) -> PathBuf {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, "x").unwrap();
    p
}

fn snapshot(cwd: &Path) -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("file-links".into()),
            cwd: cwd.display().to_string(),
            title: None,
            created: "2026-12-17T10:00:00Z".into(),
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
        busy: false,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

fn answer(text: &str) -> Event {
    Event::ItemCommitted(TranscriptItem {
        id: ItemId(1),
        epoch: 0,
        turn: 1,
        origin: Origin::Assistant,
        message: Message::new(
            MsgRole::Assistant,
            vec![ContentBlock::Text { text: text.into() }],
        ),
        tokens: TokenCount::default(),
        shown: Default::default(),
    })
}

/// The session view in `cwd` showing `text` as an answer, opening files with `opener`.
fn view(cwd: &Path, text: &str, opener: Opener, rec: &Recorder) -> Harness<'static, SessionUi> {
    view_with(cwd, text, opener, rec, Vec::new())
}

/// [`view`] of a session that changed the files in `changes`.
fn view_with(
    cwd: &Path,
    text: &str,
    opener: Opener,
    rec: &Recorder,
    changes: Vec<low_types::FileChangeSummary>,
) -> Harness<'static, SessionUi> {
    let opts = GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: cwd.join(".ui/themes"),
        prefs: Default::default(),
        prefs_file: cwd.join(".ui/ui.toml"),
        auto_allowed: false,
    };
    let snap = Snapshot {
        changes,
        ..snapshot(cwd)
    };
    let mut ui = SessionUi::new(&snap, Box::new(rec.clone()), opts);
    ui.set_opener(opener);
    ui.apply(&answer(text));
    let mut h = Harness::builder()
        .with_size(vec2(1000.0, 700.0))
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui);
    h.run_ok();
    h
}

/// Click the middle of the answer's text whose words contain `words`: the addresses the
/// click asked the browser to open.
fn click_text(h: &mut Harness<'static, SessionUi>, words: &str) -> Vec<String> {
    let at = h
        .query_all_by_role(Role::Label)
        .find(|n| {
            let a = n.accesskit_node();
            a.label().or(a.value()).is_some_and(|l| l.contains(words))
        })
        .unwrap_or_else(|| panic!("no text {words:?}"))
        .rect()
        .center();
    h.hover_at(at);
    h.run_ok();
    h.drag_at(at);
    h.run_ok();
    // The release alone, so that this step's output is the click's frame.
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    let urls = h
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    h.remove_cursor();
    h.run_ok();
    urls
}

fn toasts(h: &mut Harness<'static, SessionUi>) -> Vec<String> {
    h.state_mut()
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            SessionRequest::Toast(t) => Some(t),
            _ => None,
        })
        .collect()
}

/// The owner's case: the model links the video it made, its path relative to the session's
/// folder and with spaces in it; a click opens that file, by its full path.
#[test]
fn a_link_to_a_file_opens_it_from_the_session_folder() {
    let dir = tmp("link");
    let clip = write(&dir, "out dir/my clip.mp4");
    for md in [
        "[the clip](<out dir/my clip.mp4>)",
        "[the clip](out%20dir/my%20clip.mp4)",
    ] {
        let (opener, opened) = recording(None);
        let rec = Recorder::default();
        let mut h = view(&dir, md, opener, &rec);
        let browsed = click_text(&mut h, "the clip");
        assert_eq!(*opened.lock().unwrap(), std::slice::from_ref(&clip), "{md}");
        assert!(browsed.is_empty(), "not through the browser: {browsed:?}");
        assert!(toasts(&mut h).is_empty());
        assert!(rec.0.lock().unwrap().is_empty(), "no diff asked for");
    }
}

/// A link to a text file the session changed shows its diff; one to a binary file it made
/// (the video) opens the file, as its diff has no lines.
#[test]
fn a_link_to_a_changed_file_shows_its_diff_unless_it_is_binary() {
    let dir = tmp("changed");
    let clip = write(&dir, "out/clip.mp4");
    write(&dir, "src/lib.rs");
    let changes = vec![
        low_types::FileChangeSummary {
            path: "src/lib.rs".into(),
            added: 2,
            edits: 1,
            ..Default::default()
        },
        low_types::FileChangeSummary {
            path: "out/clip.mp4".into(),
            created: true,
            edits: 1,
            hunks: Some(0),
            binary: true,
            ..Default::default()
        },
    ];
    for (md, words) in [
        ("[the code](src/lib.rs)", "the code"),
        ("[the clip](out/clip.mp4)", "the clip"),
    ] {
        let (opener, opened) = recording(None);
        let rec = Recorder::default();
        let mut h = view_with(&dir, md, opener, &rec, changes.clone());
        click_text(&mut h, words);
        let ops = rec.0.lock().unwrap().clone();
        if words == "the code" {
            assert!(opened.lock().unwrap().is_empty(), "{md}");
            assert!(
                matches!(ops.as_slice(), [Op::FileDiff { path }] if path == "src/lib.rs"),
                "{ops:?}"
            );
        } else {
            assert_eq!(*opened.lock().unwrap(), std::slice::from_ref(&clip));
            assert!(ops.is_empty(), "no diff asked for: {ops:?}");
        }
    }
}

/// A file that is gone is said in a toast; nothing is opened.
#[test]
fn a_link_to_a_file_that_is_gone_is_said() {
    let dir = tmp("gone");
    let (opener, opened) = recording(None);
    let mut h = view(
        &dir,
        "[the clip](out/gone.mp4)",
        opener,
        &Recorder::default(),
    );
    click_text(&mut h, "the clip");
    assert!(opened.lock().unwrap().is_empty());
    assert_eq!(
        toasts(&mut h),
        ["Could not open out/gone.mp4: it is not there any more"]
    );
}

/// A reference chip (`path:line`) opens the file the same way.
#[test]
fn a_reference_chip_opens_its_file() {
    let dir = tmp("chip");
    let notes = write(&dir, "notes/plan.txt");
    let (opener, opened) = recording(None);
    let mut h = view(
        &dir,
        "See notes/plan.txt:3 for it.",
        opener,
        &Recorder::default(),
    );
    h.get_by_role_and_label(Role::Link, "notes/plan.txt:3, reference")
        .click();
    h.run_ok();
    assert_eq!(*opened.lock().unwrap(), [notes]);
}

/// A web address is no file: it opens in the browser, as before.
#[test]
fn a_web_link_opens_in_the_browser() {
    let dir = tmp("web");
    let (opener, opened) = recording(None);
    let mut h = view(
        &dir,
        "[the docs](https://docs.rs/egui)",
        opener,
        &Recorder::default(),
    );
    let browsed = click_text(&mut h, "the docs");
    assert!(opened.lock().unwrap().is_empty());
    assert_eq!(browsed, ["https://docs.rs/egui"]);
}

/// Where a path is looked for: relative in the session's folder, `~/` in the home folder,
/// absolute as it is; a folder is opened too (in the file manager); a missing one is not.
#[test]
fn paths_are_found_in_the_session_folder_or_home() {
    let dir = tmp("paths");
    let home = tmp("home");
    let clip = write(&dir, "out dir/my clip.mp4");
    let movie = write(&home, "Movies/été 2026.mov");
    let (opener, opened) = recording(Some(home.clone()));
    let cwd = dir.display().to_string();
    assert_eq!(opener.open_in(&cwd, "out dir/my clip.mp4"), Ok(()));
    assert_eq!(opener.open_in(&cwd, "./out dir/my clip.mp4"), Ok(()));
    assert_eq!(opener.open_in(&cwd, "~/Movies/été 2026.mov"), Ok(()));
    assert_eq!(opener.open_in(&cwd, &clip.display().to_string()), Ok(()));
    assert_eq!(opener.open_in(&cwd, "out dir"), Ok(()));
    assert_eq!(
        opener.open_in(&cwd, "out dir/gone.mp4"),
        Err("Could not open out dir/gone.mp4: it is not there any more".into())
    );
    let got = opened.lock().unwrap().clone();
    assert_eq!(
        got,
        [
            clip.clone(),
            dir.join("./out dir/my clip.mp4"),
            movie,
            clip,
            dir.join("out dir")
        ]
    );
    // What the system's opener says goes into the toast.
    let failing = Opener {
        open: Arc::new(|_: &Path| Err("no application".into())),
        home: None,
    };
    assert_eq!(
        failing.open_in(&cwd, "out dir"),
        Err("Could not open out dir: no application".into())
    );
}
