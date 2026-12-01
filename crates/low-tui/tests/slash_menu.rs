//! The command menu (ui-spec.md 5.17) and pasting an image from the clipboard
//! (plan-attachments 7.6) in the terminal, on a test terminal.
//!
//! `/` at the start of the message lists the commands above the box; typing filters; ↑ ↓
//! move; Tab or Enter put one in; Enter runs one typed in full; Esc closes; a click picks.
//! A name no command has is drawn in the warning colour with a hint, and Enter keeps it.
//! Ctrl+V and an empty paste read a fake clipboard: an image is staged as "Pasted image",
//! copied files attach.
//!
//! `LOW_SLASH_SHOTS=<dir>` writes the screens the tests draw there, as text.

use low_tui::clipboard::Clipboard;
use low_tui::{
    FileHost, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind, Staging,
    TuiOptions, TuiSession, UiPrefs,
};
use low_types::{
    BlobId, Command, ContextMeter, FileBlock, FileFacts, FileKind, FilePlan, FileTotal,
    InputLimits, Level, ModelRef, Op, PermissionMode, Room, SentAs, SessionId, SessionInfo,
    SessionStats, Snapshot, StagedFile,
};
use ratatui::style::Color;
use ratatui::{Terminal, backend::TestBackend};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn snapshot(cwd: &Path) -> Snapshot {
    Snapshot {
        inputs: Some(InputLimits::default()),
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("menu".into()),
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

/// A folder of the test's own, removed when dropped.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("low-tui-menu-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(std::fs::canonicalize(&d).unwrap())
}

/// What a stage was asked for: the path and the name it is to be shown under.
type Staged = Arc<Mutex<Vec<(PathBuf, Option<String>)>>>;

/// Stages at once from the file's name; remembers what it staged.
struct Files(Staged);

fn staged_file(path: &Path, name: &str, bytes: u64) -> StagedFile {
    let mut h = 0u64;
    for b in path.to_string_lossy().bytes() {
        h = h.wrapping_mul(31).wrapping_add(b as u64);
    }
    StagedFile {
        blob: BlobId(format!("{h:016x}").repeat(4)),
        name: name.into(),
        media_type: "image/png".into(),
        kind: FileKind::Image,
        bytes,
        facts: FileFacts {
            width: Some(2),
            height: Some(2),
            ..Default::default()
        },
        thumb: None,
    }
}

impl FileHost for Files {
    fn stage(&self, path: PathBuf, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let file = staged_file(&path, &name, 10);
        self.0.lock().unwrap().push((path, None));
        on(Staging::Done(Ok(file)));
    }

    fn stage_pasted(&self, path: PathBuf, name: &str, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        let file = staged_file(&path, name, bytes);
        self.0.lock().unwrap().push((path, Some(name.into())));
        on(Staging::Done(Ok(file)));
    }

    fn plan(&self, file: &FileBlock, _: &InputLimits, _: &Room) -> FilePlan {
        FilePlan {
            sent: SentAs::Native,
            tokens: 10,
            bytes: file.bytes,
            secs: None,
            width: None,
            height: None,
            part: None,
            facts: "2 × 2 · 1 KB · ≈ 10 tok".into(),
            level: Level::Info,
            note: None,
            short: None,
            offers: Vec::new(),
        }
    }

    fn total(&self, plans: &[FilePlan], _: &Room) -> FileTotal {
        FileTotal {
            files: plans.len() as u32,
            tokens: 10,
            bytes: 0,
            secs: None,
            cost_usd: None,
            line: String::new(),
            fits: true,
        }
    }

    fn sniff(&self, path: &Path) -> Option<FileKind> {
        let ext = path.extension()?.to_string_lossy().into_owned();
        (ext == "png").then_some(FileKind::Image)
    }
}

/// What the fake clipboard holds: files, text, an image.
type Held = (Vec<PathBuf>, Option<String>, Option<Vec<u8>>);

/// A clipboard with what the test put on it (never the user's).
#[derive(Clone, Default)]
struct Board(Arc<Mutex<Held>>);

impl Clipboard for Board {
    fn files(&mut self) -> Vec<PathBuf> {
        self.0.lock().unwrap().0.clone()
    }
    fn text(&mut self) -> Option<String> {
        self.0.lock().unwrap().1.clone()
    }
    fn image(&mut self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().2.clone()
    }
}

struct T {
    s: TuiSession,
    ops: RefCell<Vec<Op>>,
    term: Terminal<TestBackend>,
    _dir: Dir,
}

impl T {
    fn new(tag: &str, w: u16, h: u16) -> T {
        let d = dir(tag);
        let opts = TuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: d.0.join("themes"),
            prefs: UiPrefs::default(),
            prefs_file: d.0.join("ui.toml"),
            auto_allowed: false,
            gui_available: false,
            intro: false,
        };
        let mut s = TuiSession::new(&snapshot(&d.0), opts);
        s.set_truecolor(true);
        T {
            s,
            ops: RefCell::new(Vec::new()),
            term: Terminal::new(TestBackend::new(w, h)).unwrap(),
            _dir: d,
        }
    }

    fn press(&mut self, code: KeyCode, mods: KeyModifiers) {
        let ops = &self.ops;
        let sink = |op: Op| ops.borrow_mut().push(op);
        self.s.on_key(KeyEvent::new(code, mods), &sink);
    }

    fn key(&mut self, code: KeyCode) {
        self.press(code, KeyModifiers::NONE);
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c));
        }
    }

    fn draw(&mut self) {
        let s = &mut self.s;
        self.term.draw(|f| s.draw(f)).unwrap();
    }

    fn screen(&mut self) -> String {
        self.draw();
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

    /// Write the screen to `$LOW_SLASH_SHOTS/<name>.txt`, when set.
    fn shot(&mut self, name: &str) -> String {
        let screen = self.screen();
        if let Ok(dir) = std::env::var("LOW_SLASH_SHOTS") {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(Path::new(&dir).join(format!("{name}.txt")), &screen);
        }
        screen
    }

    /// Where `text` is on the screen as last drawn.
    fn find(&self, text: &str) -> Option<(u16, u16)> {
        let buf = self.term.backend().buffer();
        for y in 0..buf.area.height {
            let line: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
            if let Some(i) = line.find(text) {
                let x = line[..i].chars().count() as u16;
                return Some((x, y));
            }
        }
        None
    }

    fn fg_at(&self, (x, y): (u16, u16)) -> Color {
        self.term.backend().buffer()[(x, y)].fg
    }

    fn notes(&self) -> Vec<String> {
        self.s
            .state()
            .cells
            .iter()
            .filter(|c| matches!(c.kind, low_view::state::CellKind::Notice(_)))
            .map(|c| c.text.clone())
            .collect()
    }

    /// The files staged by now, once the paste's writer is done.
    fn wait_tray(&mut self, n: usize) {
        for _ in 0..200 {
            self.s.poll_files();
            if self.s.tray().len() >= n {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the tray has {} files, not {n}", self.s.tray().len());
    }
}

fn rgb(c: low_view::Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

#[test]
fn a_slash_lists_the_commands_above_the_box() {
    let mut t = T::new("open", 100, 30);
    t.type_text("/");
    let screen = t.shot("menu-slash");
    assert!(screen.contains("Commands"), "{screen}");
    // Each row: the name, its arguments, what it does.
    assert!(screen.contains("›/help"), "{screen}");
    assert!(screen.contains("keys and commands"), "{screen}");
    assert!(
        screen.contains("/mode plan|ask|accept-edits|auto|allow-all"),
        "{screen}"
    );
    // Eight rows, then it scrolls; its keys at its foot.
    assert!(screen.contains(" 1/26 "), "{screen}");
    assert!(screen.contains(low_view::slash::MENU_KEYS), "{screen}");
    assert!(
        screen.contains("/clear") && !screen.contains("/stats"),
        "eight rows: {screen}"
    );
    // Down past the eighth row scrolls the list.
    for _ in 0..9 {
        t.key(KeyCode::Down);
    }
    let screen = t.screen();
    assert!(screen.contains("›/usage"), "{screen}");
    assert!(screen.contains(" 10/26 "), "{screen}");
    assert!(!screen.contains("/help "), "{screen}");
    // Up from the first wraps to the last.
    t.s.set_draft("");
    t.type_text("/");
    t.key(KeyCode::Up);
    assert!(t.screen().contains("›/quit"));
}

#[test]
fn typing_filters_and_tab_or_enter_puts_the_command_in() {
    let mut t = T::new("filter", 100, 30);
    t.type_text("/co");
    let screen = t.shot("menu-filter");
    assert!(screen.contains("›/context"), "{screen}");
    assert!(screen.contains(" /compact"), "{screen}");
    assert!(!screen.contains("/help"), "{screen}");
    t.key(KeyCode::Down);
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "/compact ");
    assert!(
        !t.screen().contains("Commands"),
        "closed once a command is in"
    );
    // Enter puts in a command not yet typed in full ...
    t.s.set_draft("");
    t.type_text("/mod");
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "/mode ");
    assert!(t.ops.borrow().is_empty());
    // ... and runs one that is.
    t.s.set_draft("");
    t.type_text("/compact");
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "");
    assert_eq!(
        t.ops.borrow().as_slice(),
        [Op::Command {
            command: Command::Compact
        }]
    );
}

#[test]
fn esc_closes_the_menu_and_keeps_the_text() {
    let mut t = T::new("esc", 100, 30);
    t.type_text("/th");
    assert!(t.screen().contains("›/theme"));
    t.key(KeyCode::Esc);
    assert!(!t.screen().contains("Commands"));
    assert_eq!(t.s.draft(), "/th");
    // It stays closed until the name changes; Tab opens it again.
    t.type_text("i");
    assert!(t.screen().contains("›/thinking"));
    t.key(KeyCode::Esc);
    t.key(KeyCode::Tab);
    assert!(t.screen().contains("›/thinking"));
}

#[test]
fn a_command_no_one_has_is_marked_and_enter_keeps_it() {
    let mut t = T::new("unknown", 100, 30);
    t.type_text("/xyz");
    let screen = t.shot("menu-unknown");
    assert!(screen.contains(low_view::slash::NO_MATCH), "{screen}");
    assert!(
        screen.contains(&low_view::slash::unknown_hint("/xyz")),
        "{screen}"
    );
    let theme = low_view::theme::low_dark();
    let at = t.find("/xyz").unwrap();
    assert_eq!(t.fg_at(at), rgb(theme.colors.warning));
    // Enter does not send it as text: it stays, and says so.
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "/xyz");
    assert!(t.ops.borrow().is_empty());
    assert_eq!(
        t.notes().last().unwrap(),
        &low_view::slash::unknown_note("/xyz")
    );
    // With arguments too.
    t.type_text(" now");
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "/xyz now");
    assert!(t.ops.borrow().is_empty());
    // Tab lists them all; a choice takes the name's place and keeps the arguments.
    t.key(KeyCode::Tab);
    let screen = t.shot("menu-unknown-tab");
    assert!(screen.contains("›/help"), "{screen}");
    t.key(KeyCode::Down);
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "/mode now");
    // `//` sends it as text.
    t.s.set_draft("//xyz is a path");
    t.key(KeyCode::Enter);
    assert!(matches!(
        t.ops.borrow().last(),
        Some(Op::UserMessage { text, .. }) if text == "/xyz is a path"
    ));
}

#[test]
fn a_known_command_is_drawn_in_the_accent() {
    let mut t = T::new("known", 100, 30);
    t.s.set_commands(vec![low_core::commands::UserCommand {
        name: "/review".into(),
        description: Some("review the diff".into()),
        argument_hint: Some("<file>".into()),
        body: "Review $ARGUMENTS".into(),
        file: PathBuf::from("review.md"),
    }]);
    let theme = low_view::theme::low_dark();
    // The user's own commands are listed, after the built-in ones.
    t.type_text("/rev");
    let screen = t.shot("menu-user");
    assert!(screen.contains("›/review <file>"), "{screen}");
    assert!(screen.contains("review the diff"), "{screen}");
    t.type_text("iew src/lib.rs");
    t.draw();
    let at = t.find("/review src").unwrap();
    assert_eq!(t.fg_at(at), rgb(theme.colors.accent));
    let rest = t.find("src/lib.rs").unwrap();
    assert_eq!(t.fg_at(rest), rgb(theme.colors.text));
    // An alias the menu does not list is known too: no menu, no hint.
    t.s.set_draft("");
    t.type_text("/ask");
    let screen = t.screen();
    assert!(
        !screen.contains("Commands") && !screen.contains("No command"),
        "{screen}"
    );
}

#[test]
fn the_menu_fits_a_small_terminal_and_a_click_picks_a_row() {
    let mut t = T::new("small", 40, 12);
    t.type_text("/");
    let screen = t.shot("menu-small");
    let rows = screen
        .lines()
        .filter(|l| l.contains("│ /") || l.contains("│›/"))
        .count();
    assert!((1..8).contains(&rows), "{rows} rows: {screen}");
    assert!(
        screen.lines().next().unwrap().contains("low"),
        "the header stays: {screen}"
    );
    // A click on a row puts that command in.
    let (x, y) = t.find(" /mode").unwrap();
    let ops = RefCell::new(Vec::new());
    let sink = |op: Op| ops.borrow_mut().push(op);
    t.s.on_mouse(
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x + 2,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
        &sink,
    );
    assert_eq!(t.s.draft(), "/mode ");
    // The wheel over it moves the choice.
    t.s.set_draft("");
    t.type_text("/");
    t.draw();
    let (x, y) = t.find("›/help").unwrap();
    t.s.on_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: x + 3,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
        &sink,
    );
    assert!(t.screen().contains("›/mode"));
    // Too small for any row: nothing is drawn, and the keys still work.
    let mut tiny = T::new("tiny", 30, 6);
    tiny.type_text("/he");
    tiny.screen();
    tiny.key(KeyCode::Tab);
    assert_eq!(tiny.s.draft(), "/help ");
}

#[test]
fn ctrl_v_pastes_an_image_as_a_pasted_image_file() {
    let mut t = T::new("image", 100, 30);
    let staged: Staged = Arc::default();
    t.s.set_files(Arc::new(Files(staged.clone())));
    let board = Board::default();
    t.s.set_clipboard(Box::new(board.clone()));
    let paste_dir = t._dir.0.join("paste");
    t.s.set_paste_dir(paste_dir.clone());
    // The empty box says Ctrl+V pastes an image.
    assert!(t.screen().contains("Ctrl+V pastes an image"));
    let png = b"\x89PNG\r\n\x1a\nfake".to_vec();
    board.0.lock().unwrap().2 = Some(png.clone());
    t.press(KeyCode::Char('v'), KeyModifiers::CONTROL);
    t.wait_tray(1);
    let screen = t.shot("paste-image");
    assert!(screen.contains("Pasted image"), "{screen}");
    let got = staged.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1.as_deref(), Some("Pasted image"));
    assert!(got[0].0.starts_with(&paste_dir));
    assert_eq!(std::fs::read(&got[0].0).unwrap(), png);
    assert_eq!(t.s.draft(), "");
    // A terminal's empty paste does the same.
    t.s.on_paste("");
    t.wait_tray(2);
    // Text with the image is text: inserted, nothing staged.
    board.0.lock().unwrap().1 = Some("a caption".into());
    t.press(KeyCode::Char('v'), KeyModifiers::CONTROL);
    assert_eq!(t.s.draft(), "a caption");
    assert_eq!(staged.lock().unwrap().len(), 2);
}

#[test]
fn copied_files_attach_and_an_empty_clipboard_says_so() {
    let mut t = T::new("files", 100, 30);
    let staged: Staged = Arc::default();
    t.s.set_files(Arc::new(Files(staged.clone())));
    let board = Board::default();
    t.s.set_clipboard(Box::new(board.clone()));
    let outside = dir("files-outside");
    let shot = outside.0.join("shot one.png");
    std::fs::write(&shot, b"x").unwrap();
    // A file copied in the Finder: Ctrl+V attaches it.
    board.0.lock().unwrap().0 = vec![shot.clone()];
    board.0.lock().unwrap().1 = Some("shot one.png".into());
    t.press(KeyCode::Char('v'), KeyModifiers::CONTROL);
    t.wait_tray(1);
    assert_eq!(staged.lock().unwrap()[0], (shot.clone(), None));
    // The terminal's own paste of it (its name) is that file too: attached already.
    t.s.on_paste("shot one.png");
    t.wait_tray(1);
    assert_eq!(staged.lock().unwrap().len(), 2);
    assert_eq!(
        t.notes().last().unwrap(),
        "shot one.png is attached already."
    );
    assert_eq!(t.s.draft(), "");
    // Other text is text.
    t.s.on_paste("hello there");
    assert_eq!(t.s.draft(), "hello there");
    // Nothing on the clipboard.
    *board.0.lock().unwrap() = Default::default();
    t.press(KeyCode::Char('v'), KeyModifiers::CONTROL);
    assert_eq!(
        t.notes().last().unwrap(),
        "the clipboard holds no text, image or file to paste"
    );
    // A view with no clipboard says it cannot read one.
    let mut bare = T::new("bare", 100, 30);
    assert!(!bare.screen().contains("Ctrl+V"));
    bare.press(KeyCode::Char('v'), KeyModifiers::CONTROL);
    assert!(
        bare.notes()
            .last()
            .unwrap()
            .contains("cannot read the clipboard")
    );
}
