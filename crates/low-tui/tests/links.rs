//! Links in an answer, with the mouse on: a click on a link to a local file opens the file
//! (found in the session's folder) with the system's default application, a click on a web
//! address opens the browser, a `path:line` reference opens its file. The opener is a
//! recorder here, so nothing is launched.

use low_tui::{
    KeyModifiers, LinkTarget, MouseButton, MouseEvent, MouseEventKind, TuiOptions, TuiSession,
    UiPrefs, link_target,
};
use low_types::{
    ContentBlock, ContextMeter, Event, ItemId, Message, ModelRef, Op, Origin, PermissionMode, Role,
    SessionId, SessionInfo, SessionStats, Snapshot, TokenCount, TranscriptItem,
};
use low_view::CellKind;
use ratatui::{Terminal, backend::TestBackend};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A folder of its own for each caller (tests run at once), named `tag`.
fn tmp(tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let d = std::env::temp_dir()
        .join(format!("low-tui-links-{}-{n}", std::process::id()))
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
            id: SessionId("links".into()),
            cwd: cwd.display().to_string(),
            title: None,
            created: "now".into(),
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

fn options(dir: &Path) -> TuiOptions {
    TuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join(".ui/themes"),
        prefs: UiPrefs::default(),
        prefs_file: dir.join(".ui/ui.toml"),
        auto_allowed: false,
        gui_available: false,
        intro: false,
    }
}

fn answer(text: &str) -> Event {
    Event::ItemCommitted(TranscriptItem {
        id: ItemId(1),
        epoch: 0,
        turn: 1,
        origin: Origin::Assistant,
        message: Message::new(
            Role::Assistant,
            vec![ContentBlock::Text { text: text.into() }],
        ),
        tokens: TokenCount::default(),
        shown: Default::default(),
    })
}

struct Run {
    tui: TuiSession,
    term: Terminal<TestBackend>,
    opened: Arc<Mutex<Vec<LinkTarget>>>,
}

impl Run {
    /// A session in `cwd` showing `text` as an answer, on a `width` x 24 terminal.
    fn new(cwd: &Path, text: &str, width: u16) -> Self {
        let mut tui = TuiSession::new(&snapshot(cwd), options(cwd));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let log = opened.clone();
        tui.set_link_opener(Arc::new(move |t: &LinkTarget| {
            log.lock().unwrap().push(t.clone());
            Ok(())
        }));
        tui.apply(&answer(text));
        let mut run = Self {
            tui,
            term: Terminal::new(TestBackend::new(width, 24)).unwrap(),
            opened,
        };
        run.draw();
        run
    }

    fn draw(&mut self) {
        let tui = &mut self.tui;
        self.term.draw(|f| tui.draw(f)).unwrap();
    }

    /// Where `words` start on screen: every place, top to bottom.
    fn find(&self, words: &str) -> Vec<(u16, u16)> {
        let buf = self.term.backend().buffer();
        let mut found = Vec::new();
        for y in 0..buf.area.height {
            let mut row = String::new();
            let mut cols = Vec::new();
            for x in 0..buf.area.width {
                let sym = buf[(x, y)].symbol();
                for _ in 0..sym.len() {
                    cols.push(x);
                }
                row.push_str(sym);
            }
            let mut from = 0;
            while let Some(i) = row[from..].find(words) {
                found.push((cols[from + i], y));
                from += i + 1;
            }
        }
        found
    }

    fn click(&mut self, (column, row): (u16, u16)) {
        let sink = |_: Op| {};
        self.tui.on_mouse(
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            },
            &sink,
        );
        self.draw();
    }

    fn opened(&self) -> Vec<LinkTarget> {
        self.opened.lock().unwrap().clone()
    }

    fn notes(&self) -> Vec<String> {
        self.tui
            .state()
            .cells
            .iter()
            .filter(|c| matches!(c.kind, CellKind::Notice(_)))
            .map(|c| c.text.clone())
            .collect()
    }
}

/// The owner's case: the video's link, relative and with spaces, opens the file by its
/// full path; the words around it open nothing.
#[test]
fn a_click_on_a_file_link_opens_the_file() {
    let dir = tmp("file");
    let clip = write(&dir, "out dir/my clip.mp4");
    for md in [
        "Saved [the clip](<out dir/my clip.mp4>) for you.",
        "Saved [the clip](out%20dir/my%20clip.mp4) for you.",
        "Saved [the clip](file://localhost/CWD/out%20dir/my%20clip.mp4) for you.",
    ] {
        // The folder as a file URL's path: `/tmp/…`, or `/C:/Users/…` on Windows.
        let path = dir.display().to_string().replace('\\', "/");
        let path = if path.starts_with('/') {
            path
        } else {
            format!("/{path}")
        };
        let md = md.replace("/CWD", &path);
        let mut run = Run::new(&dir, &md, 80);
        let at = run.find("the clip")[0];
        run.click((at.0 - 2, at.1));
        assert!(run.opened().is_empty(), "the words before the link: {md}");
        run.click((at.0 + 5, at.1));
        assert_eq!(run.opened(), [LinkTarget::File(clip.clone())], "{md}");
        assert!(run.notes().is_empty());
    }
}

/// A link that wraps opens from each of its lines.
#[test]
fn a_wrapped_link_opens_from_every_line() {
    let dir = tmp("wrap");
    let clip = write(&dir, "clip.mp4");
    let mut run = Run::new(
        &dir,
        "Here: [the very long name of the clip that was made](clip.mp4).",
        30,
    );
    let first = run.find("the very")[0];
    let last = run.find("made")[0];
    assert!(last.1 > first.1, "the link wraps");
    run.click(first);
    run.click(last);
    assert_eq!(
        run.opened(),
        [LinkTarget::File(clip.clone()), LinkTarget::File(clip)]
    );
}

/// A web address opens in the browser; a `path:line` reference opens its file; a file that
/// is gone is said in a note.
#[test]
fn web_links_references_and_missing_files() {
    let dir = tmp("kinds");
    let notes = write(&dir, "notes/plan.txt");
    let mut run = Run::new(
        &dir,
        "Read [the docs](https://docs.rs/ratatui), see notes/plan.txt:3, or [gone](out/gone.mp4).",
        100,
    );
    run.click(run.find("the docs")[0]);
    run.click(run.find("notes/plan.txt:3")[0]);
    assert_eq!(
        run.opened(),
        [
            LinkTarget::Url("https://docs.rs/ratatui".into()),
            LinkTarget::File(notes)
        ]
    );
    run.click(run.find("gone")[0]);
    assert_eq!(run.opened().len(), 2);
    assert_eq!(
        run.notes(),
        ["Could not open out/gone.mp4: it is not there any more"]
    );
}

#[test]
fn what_a_link_opens() {
    let dir = tmp("target");
    let home = tmp("home");
    let clip = write(&dir, "out dir/my clip.mp4");
    let movie = write(&home, "Movies/a b.mov");
    let t = |href: &str| link_target(href, &dir, Some(&home));
    assert_eq!(
        t("low:file:out%20dir/my%20clip.mp4:3"),
        Ok(Some(LinkTarget::File(clip.clone())))
    );
    assert_eq!(
        t("low:file:~/Movies/a%20b.mov"),
        Ok(Some(LinkTarget::File(movie)))
    );
    assert_eq!(
        t(&low_view::markdown::file_href(
            &clip.display().to_string(),
            None
        )),
        Ok(Some(LinkTarget::File(clip)))
    );
    assert_eq!(
        t("low:file:out%20dir"),
        Ok(Some(LinkTarget::File(dir.join("out dir"))))
    );
    assert_eq!(
        t("low:file:gone.txt"),
        Err("Could not open gone.txt: it is not there any more".into())
    );
    assert_eq!(
        t("https://x.example/a"),
        Ok(Some(LinkTarget::Url("https://x.example/a".into())))
    );
    assert_eq!(
        t("mailto:a@b.example"),
        Ok(Some(LinkTarget::Url("mailto:a@b.example".into())))
    );
    assert_eq!(t("low:#6.3"), Ok(None));
    assert_eq!(t("ssh://host/x"), Ok(None));
}
