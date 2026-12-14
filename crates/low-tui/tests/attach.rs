//! Attached files in the terminal (plan-attachments 7.13): `/attach` with its flags and
//! path completion, the tray's lines, Enter held by a choice, `/detach`, `/files`, a
//! pasted path, a sent message's file lines and `#` completion of file handles.
//!
//! A [`TuiSession`] on a test terminal with a fake [`FileHost`]: it stages at once from
//! the file's name and plans by a small table, so the interface is tested without the
//! store or the readers.

use low_tui::{
    FileHost, KeyCode, KeyEvent, KeyModifiers, Staging, TuiOptions, TuiSession, UiPrefs,
};
use low_types::{
    BlobId, ContentBlock, ContextMeter, Event, FileBlock, FileFacts, FileForm, FileKind, FilePart,
    FilePlan, FileSend, FileTotal, InputLimits, ItemId, Level, Message, ModelRef, Offer, OfferId,
    Op, Origin, PermissionMode, Role, Room, SentAs, SessionId, SessionInfo, SessionStats, Snapshot,
    StagePhase, StageProgress, StagedFile, TokenCount, TranscriptItem,
};
use ratatui::{Terminal, backend::TestBackend};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A folder with the files the tests attach, removed when dropped.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("low-tui-attach-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("docs")).unwrap();
    for f in [
        "screenshot.png",
        "report.pdf",
        "scan.pdf",
        "clip.mp4",
        "notes.md",
        "docs/brief.docx",
        "My Report.pdf",
    ] {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    Dir(low_types::fs::canonicalize(&d).unwrap())
}

fn blob(name: &str) -> BlobId {
    let mut h = 0u64;
    for b in name.bytes() {
        h = h.wrapping_mul(31).wrapping_add(b as u64);
    }
    BlobId(format!("{h:016x}").repeat(4))
}

/// Stages from the name alone, at once; plans by a table.
struct Fake;

fn staged(name: &str) -> Result<StagedFile, String> {
    let (kind, media, facts) = match name.rsplit('.').next().unwrap_or("") {
        "png" => (
            FileKind::Image,
            "image/png",
            FileFacts {
                width: Some(1456),
                height: Some(819),
                ..Default::default()
            },
        ),
        "pdf" => (
            FileKind::Pdf,
            "application/pdf",
            FileFacts {
                pages: Some(12),
                text_layer: Some(!name.starts_with("scan")),
                ..Default::default()
            },
        ),
        "md" => (
            FileKind::Text,
            "text/markdown",
            FileFacts {
                lines: Some(212),
                ..Default::default()
            },
        ),
        "docx" => (FileKind::Doc, "application/docx", FileFacts::default()),
        _ => {
            return Err(format!(
                "{name} is a video. LOW does not read audio or video."
            ));
        }
    };
    Ok(StagedFile {
        blob: blob(name),
        name: name.into(),
        media_type: media.into(),
        kind,
        bytes: 1000,
        facts,
        thumb: None,
    })
}

impl FileHost for Fake {
    fn stage(&self, path: PathBuf, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        on(Staging::Progress(StageProgress {
            phase: StagePhase::Reading,
            done: Some(1),
            total: Some(2),
        }));
        on(Staging::Done(staged(&name)));
    }

    fn plan(&self, file: &FileBlock, _: &InputLimits, _: &Room) -> FilePlan {
        let mut p = FilePlan {
            sent: SentAs::Native,
            tokens: 1600,
            bytes: file.bytes,
            secs: None,
            width: None,
            height: None,
            part: file.part,
            facts: String::new(),
            level: Level::Info,
            note: None,
            short: None,
            offers: Vec::new(),
        };
        match (file.kind, file.facts.text_layer, file.form) {
            (FileKind::Image, ..) => p.facts = "1456 × 819 · 1 KB · ≈ 1.6K tok".into(),
            (FileKind::Pdf, Some(false), FileForm::Pages) => {
                p.sent = SentAs::Pages;
                p.tokens = 4700;
                p.facts = "PDF · pages 1–8 as images · ≈ 4.7K tok".into();
            }
            (FileKind::Pdf, Some(false), _) => {
                p.sent = SentAs::None;
                p.tokens = 0;
                p.level = Level::Warn;
                p.facts = "PDF · 12 pages".into();
                p.note = Some("scan.pdf has no text. LOW can send its pages as images.".into());
                p.short = Some("no text; this model does not read images".into());
                p.offers = vec![
                    Offer {
                        id: OfferId::Pages,
                        label: "Send pages 1–8 as images".into(),
                        send: Some(FileSend {
                            form: FileForm::Pages,
                            part: Some(FilePart {
                                pages: Some([1, 8]),
                                lines: None,
                            }),
                            ..FileSend::auto(file.blob.clone())
                        }),
                    },
                    Offer {
                        id: OfferId::Remove,
                        label: "Remove".into(),
                        send: None,
                    },
                ];
            }
            (FileKind::Pdf, ..) => {
                p.sent = SentAs::Text;
                p.tokens = 9100;
                p.facts = "PDF · 12 pages · as text · ≈ 9.1K tok".into();
            }
            _ => {
                p.sent = SentAs::Text;
                p.tokens = 2400;
                p.facts = "Markdown · 212 lines · ≈ 2.4K tok".into();
            }
        }
        p
    }

    fn total(&self, plans: &[FilePlan], _: &Room) -> FileTotal {
        let tokens = plans.iter().map(|p| p.tokens).sum();
        FileTotal {
            files: plans.len() as u32,
            tokens,
            bytes: 0,
            secs: None,
            cost_usd: Some(0.05),
            line: format!(
                "{} files · ≈ {}K tokens · about $0.05 to read once",
                plans.len(),
                tokens / 1000
            ),
            fits: true,
        }
    }

    fn sniff(&self, path: &Path) -> Option<FileKind> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        staged(&name).ok().map(|s| s.kind)
    }
}

fn snapshot(cwd: &Path) -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: Some(InputLimits::default()),
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("attach".into()),
            cwd: cwd.display().to_string(),
            title: None,
            created: "now".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter {
            window: 200_000,
            free: 180_000,
            ..Default::default()
        },
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("anthropic", "claude-opus-5-5"),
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

fn options(d: &Dir) -> TuiOptions {
    TuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: d.0.join("themes"),
        prefs: UiPrefs::default(),
        prefs_file: d.0.join("ui.toml"),
        auto_allowed: false,
        gui_available: false,
        intro: false,
    }
}

struct T {
    s: TuiSession,
    ops: RefCell<Vec<Op>>,
    term: Terminal<TestBackend>,
}

impl T {
    fn new(d: &Dir, host: bool) -> T {
        let mut s = TuiSession::new(&snapshot(&d.0), options(d));
        if host {
            s.set_files(Arc::new(Fake));
        }
        T {
            s,
            ops: RefCell::new(Vec::new()),
            term: Terminal::new(TestBackend::new(100, 30)).unwrap(),
        }
    }

    fn key(&mut self, code: KeyCode) {
        let ops = &self.ops;
        let sink = |op: Op| ops.borrow_mut().push(op);
        self.s
            .on_key(KeyEvent::new(code, KeyModifiers::NONE), &sink);
        self.s.poll_files();
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c));
        }
    }

    /// Type `line` and press Enter.
    fn enter(&mut self, line: &str) {
        self.type_text(line);
        self.key(KeyCode::Enter);
    }

    fn screen(&mut self) -> String {
        let s = &mut self.s;
        self.term.draw(|f| s.draw(f)).unwrap();
        let buf = self.term.backend().buffer();
        let mut out = String::new();
        for y in 0..buf.area.height {
            let mut line = String::new();
            for x in 0..buf.area.width {
                line.push_str(buf[(x, y)].symbol());
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    /// Every note's text, oldest first.
    fn notes(&self) -> Vec<String> {
        self.s
            .state()
            .cells
            .iter()
            .filter(|c| matches!(c.kind, low_view::state::CellKind::Notice(_)))
            .map(|c| c.text.clone())
            .collect()
    }

    fn last_note(&self) -> String {
        self.notes().pop().unwrap_or_default()
    }

    fn sent(&self) -> Vec<Op> {
        self.ops.borrow().clone()
    }
}

#[test]
fn attached_files_are_lines_above_the_prompt_and_go_with_the_message() {
    let d = dir("tray");
    let mut t = T::new(&d, true);
    t.enter("/attach screenshot.png report.pdf");
    assert_eq!(t.s.tray().len(), 2);
    let screen = t.screen();
    let row1 = screen
        .lines()
        .find(|l| l.contains("screenshot.png"))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(row1.starts_with(" files  1  screenshot.png"), "{row1}");
    assert!(row1.ends_with("1456 × 819 · 1 KB · ~1.6K tok"), "{row1}");
    let row2 = screen.lines().find(|l| l.contains("report.pdf")).unwrap();
    assert!(row2.starts_with("        2  report.pdf"), "{row2}");
    assert!(
        row2.contains("PDF · 12 pages · as text · ~9.1K tok"),
        "{row2}"
    );
    // The line above the box gives the total, in the terminal's `~`.
    assert!(
        screen.contains("2 files · ~10K tokens · about $0.05 to read once"),
        "{screen}"
    );

    t.enter("What changed between these two?");
    let ops = t.sent();
    let Some(Op::UserMessage { text, files, .. }) = ops.last() else {
        panic!("{ops:?}")
    };
    assert_eq!(text, "What changed between these two?");
    assert_eq!(
        files,
        &vec![
            FileSend::auto(blob("screenshot.png")),
            FileSend::auto(blob("report.pdf"))
        ]
    );
    assert!(t.s.tray().is_empty(), "the tray empties once sent");
    assert!(!t.screen().contains(" files  1"));
}

#[test]
fn a_file_that_needs_a_choice_holds_enter_and_names_the_way_out() {
    let d = dir("choice");
    let mut t = T::new(&d, true);
    t.enter("/attach report.pdf scan.pdf");
    let screen = t.screen();
    let row = screen.lines().find(|l| l.contains("2  scan.pdf")).unwrap();
    assert!(row.starts_with("     !  2  scan.pdf"), "{row}");
    assert!(
        row.contains("no text; this model does not read images"),
        "{row}"
    );
    assert!(row.ends_with("/detach 2"), "{row}");
    let way = "Choose how to send scan.pdf: /attach scan.pdf --pages 1-8, or /detach 2";
    assert!(screen.contains(way), "{screen}");

    t.enter("Compare them");
    assert!(t.sent().is_empty(), "Enter does not send");
    assert_eq!(t.s.draft(), "Compare them", "the text stays");
    assert_eq!(t.last_note(), way);

    // The way out, typed: the same file goes as pages 1 to 8, as images.
    t.s.set_draft("");
    t.enter("/attach scan.pdf --pages 1-8");
    assert_eq!(t.s.tray().len(), 2, "not attached twice");
    t.enter("Compare them");
    let ops = t.sent();
    let Some(Op::UserMessage { files, .. }) = ops.last() else {
        panic!("{ops:?}")
    };
    assert_eq!(files[1].form, FileForm::Pages);
    assert_eq!(files[1].part.unwrap().pages, Some([1, 8]));
}

#[test]
fn what_cannot_be_added_is_said_and_detach_takes_files_back() {
    let d = dir("detach");
    let mut t = T::new(&d, true);
    t.enter("/attach clip.mp4");
    assert!(t.s.tray().is_empty());
    assert_eq!(
        t.last_note(),
        "clip.mp4 is a video. LOW does not read audio or video."
    );
    t.enter("/attach docs");
    assert_eq!(
        t.last_note(),
        "LOW attaches files. Mention a folder with @ instead."
    );
    t.enter("/attach nothing.pdf");
    assert_eq!(t.last_note(), "nothing.pdf was not found.");
    t.enter("/attach report.pdf --frobnicate");
    assert!(t.last_note().starts_with("unknown flag --frobnicate"));

    // Quotes and escapes hold spaces.
    t.enter("/attach \"My Report.pdf\" notes.md docs/brief.docx");
    assert_eq!(t.s.tray().len(), 3);
    t.enter("/attach");
    let list = t.last_note();
    assert!(list.starts_with("3 files · ~"), "{list}");
    assert!(
        list.contains("\n  1  My Report.pdf  PDF · 12 pages · as text · ~9.1K tok"),
        "{list}"
    );
    t.enter("/detach 2");
    assert_eq!(t.last_note(), "took back notes.md");
    t.enter("/detach 9");
    assert_eq!(t.last_note(), "there is no file 9 in the tray");
    t.enter("/detach all");
    assert_eq!(t.last_note(), "took back 2 files");
    assert!(t.s.tray().is_empty());
    t.enter("/attach");
    assert!(t.last_note().starts_with("No files attached."));
}

#[test]
fn files_alone_are_a_message_and_a_view_without_a_store_says_so() {
    let d = dir("alone");
    let mut t = T::new(&d, true);
    t.enter("/attach screenshot.png");
    t.key(KeyCode::Enter);
    let ops = t.sent();
    let Some(Op::UserMessage { text, files, .. }) = ops.last() else {
        panic!("{ops:?}")
    };
    assert_eq!((text.as_str(), files.len()), ("", 1));

    let mut t = T::new(&d, false);
    t.enter("/attach screenshot.png");
    assert!(t.last_note().starts_with("this view cannot attach files"));
}

#[test]
fn tab_completes_paths_after_attach_and_at() {
    let d = dir("tab");
    let mut t = T::new(&d, true);
    t.type_text("/attach scr");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "/attach screenshot.png ");
    t.s.set_draft("/attach do");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "/attach docs/");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "/attach docs/brief.docx ");
    t.s.set_draft("/attach My");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "/attach My\\ Report.pdf ");
    // Several fit: as far as they agree, and their names.
    t.s.set_draft("look at @re");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "look at @report.pdf ");
    t.s.set_draft("look at @s");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "look at @sc");
    assert_eq!(t.last_note(), "scan.pdf  screenshot.png");
}

#[test]
fn a_pasted_path_to_an_attachable_file_becomes_a_mention() {
    let d = dir("paste");
    let mut t = T::new(&d, true);
    t.s.on_paste(&format!("{}/report.pdf", d.0.display()));
    assert_eq!(t.s.draft(), "@report.pdf ");
    // A path with a space cannot be a mention: it goes to the tray. Text stays text.
    t.s.set_draft("");
    // As a terminal pastes it: escaped on Unix, quoted on Windows.
    let spaced = d.0.join("My Report.pdf");
    if cfg!(windows) {
        t.s.on_paste(&format!("\"{}\"", spaced.display()));
    } else {
        t.s.on_paste(&spaced.display().to_string().replace(' ', "\\ "));
    }
    t.s.poll_files();
    assert_eq!(t.s.tray().len(), 1);
    t.s.on_paste(&format!("{}/notes.md", d.0.display()));
    assert_eq!(t.s.draft(), format!("{}/notes.md", d.0.display()));
}

fn file_block(name: &str, n: u32) -> FileBlock {
    let s = staged(name).unwrap();
    FileBlock {
        blob: s.blob,
        name: s.name,
        media_type: s.media_type,
        kind: s.kind,
        bytes: s.bytes,
        facts: s.facts,
        n,
        form: FileForm::Auto,
        part: None,
        edge: None,
    }
}

#[test]
fn a_sent_messages_files_are_lines_under_it_with_their_handles() {
    let d = dir("sent");
    let mut t = T::new(&d, true);
    t.s.apply(&Event::ItemCommitted(TranscriptItem {
        id: ItemId(1),
        epoch: 0,
        turn: 6,
        origin: Origin::User,
        message: Message::new(
            Role::User,
            vec![
                ContentBlock::File(file_block("screenshot.png", 1)),
                ContentBlock::File(file_block("report.pdf", 2)),
                ContentBlock::Text {
                    text: "What changed between these two?".into(),
                },
            ],
        ),
        tokens: TokenCount::default(),
        shown: Default::default(),
    }));
    let screen = t.screen();
    let lines: Vec<&str> = screen.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.contains("What changed between these two?"))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(
        lines[at + 1].starts_with("  ▸ screenshot.png · image 1456 × 819"),
        "{}",
        lines[at + 1]
    );
    assert!(lines[at + 1].ends_with("#6.f1"), "{}", lines[at + 1]);
    assert!(
        lines[at + 2].starts_with("  ▸ report.pdf · PDF · 12 pages"),
        "{}",
        lines[at + 2]
    );
    assert!(lines[at + 2].ends_with("#6.f2"), "{}", lines[at + 2]);

    // `#` completes the files' handles.
    t.s.set_draft("see #6.f");
    t.key(KeyCode::Tab);
    assert_eq!(t.last_note(), "#6.f2 report.pdf  ·  #6.f1 screenshot.png");
    t.s.set_draft("see #6.f2");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "see #6.f2 ");

    // `/files` lists them with their tokens.
    t.s.set_draft("");
    t.enter("/files");
    let files = t.last_note();
    assert!(
        files.starts_with("Files in context · ~10.7K tok"),
        "{files}"
    );
    assert!(
        files.contains("#6.f2  report.pdf      PDF · 12 pages · as text · ~9.1K tok"),
        "{files}"
    );
}
