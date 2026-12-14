//! The command menu (ui-spec.md 5.17) and pasting an image from the clipboard
//! (plan-attachments 7.6) in the terminal, on a test terminal.
//!
//! `/` at the start of the message lists the commands above the box; typing filters; ↑ ↓
//! move; Tab or Enter put one in; Enter runs one typed in full; Esc closes; a click picks.
//! A name no command has is drawn in the warning colour with a hint, and Enter keeps it.
//! Ctrl+V and an empty paste read a fake clipboard: an image is staged as "Pasted image",
//! copied files attach.
//!
//! The second stage: once a command that takes an argument is in (`/model `), the same
//! menu lists its choices (`low_view::slash::arg_menu`), filtered by what follows; Enter
//! runs the command with the choice, Tab puts it in, Esc closes it.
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
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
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
    Dir(low_types::fs::canonicalize(&d).unwrap())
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
        s.set_ascii(false);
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
    assert!(screen.contains(" 1/27 "), "{screen}");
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
    assert!(screen.contains("›/agents"), "{screen}");
    assert!(screen.contains(" 10/27 "), "{screen}");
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

// ---------------------------------------------------------------------------------------
// The second stage: a command's choices.

use low_tui::{AppHost, PlanAccount};
use low_types::{
    LocalState, ModelRow, ModelRowSource, ProjectId, ReasoningControl, ReasoningLevel,
};
use low_view::app::{AppAction, Effect, Outcome};

/// Answers the models at once (`rows`), or later (`None`: the test hands them over with
/// `on_app`); remembers what it was asked.
struct Host {
    rows: Option<Vec<ModelRow>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl AppHost for Host {
    fn run(&self, effect: Effect) -> Option<Outcome> {
        self.asked.lock().unwrap().push(format!("{effect:?}"));
        match effect {
            Effect::LoadModelRows => self.rows.clone().map(Outcome::ModelRows),
            Effect::LoadModels => Some(Outcome::Models {
                overview: Ok(Box::new(overview())),
                default_model: None,
                models_dir: "~/.local/share/low/models".into(),
            }),
            _ => None,
        }
    }

    fn project(&self) -> Option<ProjectId> {
        None
    }
}

fn model(id: &str, name: &str, group: &str, source: ModelRowSource, hint: &str) -> ModelRow {
    ModelRow {
        id: id.into(),
        name: name.into(),
        provider: id.split('/').next().unwrap().into(),
        group: group.into(),
        source,
        state: None,
        fit: None,
        read_tps: None,
        hint: (!hint.is_empty()).then(|| hint.into()),
    }
}

/// Two local models (one loaded), two Anthropic ones with a key, a ChatGPT plan's two.
fn rows() -> Vec<ModelRow> {
    use low_types::overview::Fit;
    let mut granite = model(
        "local/granite-4.2-3b",
        "granite-4.2-3b",
        "Local models",
        ModelRowSource::Local,
        "Local · reads images",
    );
    granite.state = Some(LocalState::Stopped);
    granite.fit = Some(Fit::Fits);
    let mut qwen = model(
        "local/qwen3.5-4b",
        "qwen3.5-4b",
        "Local models",
        ModelRowSource::Local,
        "Local · 118 tok/s",
    );
    qwen.state = Some(LocalState::Ready {
        port: 51234,
        ctx: 65536,
        owned: true,
    });
    qwen.fit = Some(Fit::Tight);
    let plan = "ChatGPT plan · ada@example.com";
    vec![
        granite,
        qwen,
        model(
            "anthropic/claude-opus-5-5",
            "Claude Opus 5.5",
            "Anthropic",
            ModelRowSource::ApiKey,
            "$5 / $25 · reads images",
        ),
        model(
            "anthropic/claude-sonnet-5",
            "Claude Sonnet 5",
            "Anthropic",
            ModelRowSource::ApiKey,
            "$3 / $15 · reads images",
        ),
        model(
            "chatgpt/gpt-6.2-sol",
            "GPT-6.2 Sol",
            plan,
            ModelRowSource::ChatgptPlan,
            "Plan · reads images",
        ),
        model(
            "chatgpt/gpt-6.2-mini",
            "GPT-6.2 mini",
            plan,
            ModelRowSource::ChatgptPlan,
            "Plan",
        ),
    ]
}

/// The overview's installed models, for their sizes.
fn overview() -> low_types::overview::ModelsOverview {
    serde_json::from_value(serde_json::json!({
        "machine": {
            "os": "macos", "os_version": "macOS 27.0.1", "arch": "aarch64", "cpu": "Apple M5",
            "cpu_threads": 10, "ram_total_mb": 16384, "ram_available_mb": 4210,
            "apple_silicon": true, "gpus": [], "budget_mb": 10854
        },
        "installed": [
            {"id": "granite-4.2-3b", "model": "local/granite-4.2-3b",
             "path": "/m/granite-4.2-3b-Q4_K_M.gguf", "bytes": 2_034_219_520u64, "fit": "fits"},
            {"id": "qwen3.5-4b", "model": "local/qwen3.5-4b",
             "path": "/m/qwen3.5-4b-Q4_K_M.gguf", "bytes": 2_740_000_000u64, "fit": "tight"}
        ],
        "running": [],
        "catalog": []
    }))
    .expect("an overview")
}

impl T {
    /// With a host that lists the models (`Some`: at once).
    fn with_models(mut self, rows: Option<Vec<ModelRow>>) -> (T, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        self.s.set_app_host(Arc::new(Host {
            rows,
            asked: asked.clone(),
        }));
        (self, asked)
    }

    fn ops(&self) -> Vec<Op> {
        self.ops.borrow().clone()
    }

    /// The menu's rows as drawn (between its side borders), trimmed.
    fn menu_rows(&mut self) -> Vec<String> {
        let screen = self.screen();
        let lines: Vec<&str> = screen.lines().collect();
        // The menu's box ends on the line above the message box's.
        let Some(message) = lines.iter().position(|l| l.contains("┌ message")) else {
            return Vec::new();
        };
        if message == 0 || !lines[message - 1].contains('└') {
            return Vec::new();
        }
        let Some(top) = lines[..message - 1].iter().rposition(|l| l.contains('┌')) else {
            return Vec::new();
        };
        lines[top + 1..message - 1]
            .iter()
            .map(|l| l.trim_matches(|c| c == '│' || c == ' ').to_string())
            .collect()
    }
}

#[test]
fn enter_on_model_lists_the_models_grouped_and_enter_switches() {
    let (mut t, asked) = T::new("model", 120, 40).with_models(Some(rows()));
    t.type_text("/model");
    // Typed in full, Enter lists its choices instead of saying how to use it.
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "/model ");
    assert!(t.ops().is_empty());
    let screen = t.shot("args-model-120x40");
    assert!(screen.contains("/model · choose a model"), "{screen}");
    assert!(screen.contains(low_view::slash::ARG_KEYS), "{screen}");
    let rows = t.menu_rows();
    let at = |text: &str| {
        rows.iter()
            .position(|r| r.contains(text))
            .unwrap_or_else(|| panic!("{text} not in {rows:#?}"))
    };
    // The recent ones first (the one in use, marked), then each provider's.
    assert!(at("Recent") < at("Claude Opus 5.5"));
    assert!(rows[at("Claude Opus 5.5")].contains("current"), "{rows:#?}");
    assert!(at("Claude Opus 5.5") < at("Local models"));
    assert!(at("Local models") < at("granite-4.2-3b"));
    assert!(at("granite-4.2-3b") < at("Anthropic"));
    // The local ones: what they read, whether they fit, their size, and that one loads
    // with the next message.
    let granite = &rows[at("granite-4.2-3b")];
    assert!(
        granite.contains("reads images · Fits · 2.0 GB · loads on send"),
        "{granite}"
    );
    assert!(rows[at("qwen3.5-4b")].contains("Ready"), "{rows:#?}");
    // Eight rows, then it scrolls: the plan's are below.
    assert_eq!(rows.len(), 8, "{rows:#?}");
    assert!(screen.contains(" 1/6 "), "{screen}");
    // The models were asked for once, with the overview.
    let a = asked.lock().unwrap().clone();
    assert_eq!(a, ["LoadModelRows", "LoadModels"]);

    // Typing filters: the plan's models.
    t.type_text("gpt");
    let shot = t.shot("args-model-gpt");
    let rows = t.menu_rows();
    assert_eq!(
        rows.iter()
            .map(|r| r.split("  ").next().unwrap().trim())
            .collect::<Vec<_>>(),
        [
            "ChatGPT plan · ada@example.com",
            "›GPT-6.2 Sol",
            "GPT-6.2 mini"
        ],
        "{shot}"
    );
    t.key(KeyCode::Down);
    t.key(KeyCode::Enter);
    assert_eq!(
        t.ops(),
        [Op::SetModel {
            model: ModelRef::new("chatgpt", "gpt-6.2-mini")
        }]
    );
    assert_eq!(t.s.draft(), "");

    // The model now in use is first among the recent ones next time.
    t.s.apply(&low_types::Event::ModelChanged {
        agents_off: None,
        inputs: None,
        model: ModelRef::new("chatgpt", "gpt-6.2-mini"),
        reasoning_control: None,
        place: None,
        billing: None,
        price: None,
        vision: None,
    });
    t.type_text("/model ");
    let rows = t.menu_rows();
    assert!(rows[0].contains("Recent"), "{rows:#?}");
    assert!(
        rows[1].contains("GPT-6.2 mini") && rows[1].contains("current"),
        "{rows:#?}"
    );
    assert!(rows[2].contains("Claude Opus 5.5"), "{rows:#?}");
    // Enter on the model in use says so and sends nothing.
    t.key(KeyCode::Enter);
    assert_eq!(t.ops().len(), 1);
    assert_eq!(
        t.notes().last().unwrap(),
        "GPT-6.2 mini is this session's model already"
    );

    // Esc closes it and keeps the text; Tab opens it again.
    t.type_text("/model cl");
    assert!(t.screen().contains("choose a model"));
    t.key(KeyCode::Esc);
    assert!(!t.screen().contains("choose a model"));
    assert_eq!(t.s.draft(), "/model cl");
    t.type_text("a");
    assert!(!t.screen().contains("choose a model"), "closed for /model");
    t.key(KeyCode::Tab);
    assert!(t.screen().contains("choose a model"));
    // Tab puts the choice in and closes it.
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "/model anthropic/claude-opus-5-5 ");
    assert!(!t.screen().contains("choose a model"));
}

#[test]
fn the_models_say_loading_until_they_come_and_typing_goes_on() {
    let (mut t, _) = T::new("loading", 100, 30).with_models(None);
    t.s.set_plan_accounts(vec![PlanAccount {
        provider: "chatgpt".into(),
        account: Some("ada@example.com".into()),
    }]);
    t.type_text("/model ");
    let shot = t.shot("args-model-loading");
    let rows = t.menu_rows();
    assert_eq!(rows.len(), 3, "{shot}");
    assert!(rows[0].contains("Current"));
    assert!(rows[1].contains("anthropic/claude-opus-5-5") && rows[1].contains("current"));
    assert_eq!(rows[2], "Loading…");
    // Typing goes on meanwhile.
    t.type_text("so");
    assert_eq!(t.s.draft(), "/model so");
    // The models come, without the plan's yet: it still says it is loading them.
    let without_plan: Vec<ModelRow> = rows_now()
        .into_iter()
        .filter(|r| r.provider != "chatgpt")
        .collect();
    assert!(t.s.on_app(AppAction::Done(Outcome::ModelRows(without_plan))));
    t.s.set_draft("/model ");
    let rows = t.menu_rows();
    assert!(
        rows.iter().any(|r| r.contains("Claude Sonnet 5")),
        "{rows:#?}"
    );
    let all = {
        let mut all = rows.clone();
        for _ in 0..12 {
            t.key(KeyCode::Down);
            all.extend(t.menu_rows());
        }
        all
    };
    assert!(
        all.iter().any(|r| r == "ChatGPT plan · ada@example.com"),
        "{all:#?}"
    );
    assert!(all.iter().any(|r| r == "Loading…"), "{all:#?}");
    // Then the plan's list arrives.
    assert!(t.s.on_app(AppAction::Done(Outcome::ModelRows(rows_now()))));
    t.s.set_draft("/model sol");
    let rows = t.menu_rows();
    assert!(rows.iter().any(|r| r.contains("GPT-6.2 Sol")), "{rows:#?}");
    assert!(!rows.iter().any(|r| r.contains("Loading")), "{rows:#?}");
}

fn rows_now() -> Vec<ModelRow> {
    rows()
}

#[test]
fn a_view_with_no_host_offers_the_model_in_use_and_runs_what_is_typed() {
    let mut t = T::new("nohost", 100, 30);
    t.type_text("/model ");
    let rows = t.menu_rows();
    assert!(rows[1].contains("anthropic/claude-opus-5-5"), "{rows:#?}");
    assert!(rows[2].contains("provider/model"), "{rows:#?}");
    // A model typed in full that is not listed runs as typed.
    t.type_text("openai/gpt-6");
    assert_eq!(t.menu_rows(), ["Type another as provider/model"]);
    t.key(KeyCode::Enter);
    assert_eq!(
        t.ops(),
        [Op::SetModel {
            model: ModelRef::new("openai", "gpt-6")
        }]
    );
}

#[test]
fn mode_lists_the_modes_and_allow_everything_still_asks_first() {
    let mut t = T::new("mode", 100, 30);
    t.type_text("/mode ");
    let shot = t.shot("args-mode");
    assert!(shot.contains("/mode · choose a permission mode"), "{shot}");
    let rows = t.menu_rows();
    assert_eq!(rows.len(), 4, "Auto is not offered: {rows:#?}");
    assert!(rows[0].starts_with("Plan") && rows[0].contains("Read-only."));
    assert!(
        rows[1].starts_with("›Ask") && rows[1].contains("current"),
        "{rows:#?}"
    );
    assert!(rows[3].starts_with("Allow everything"));
    // Filtering, then Enter: the confirmation first, as `/mode allow-all` typed.
    t.type_text("all");
    t.key(KeyCode::Enter);
    assert!(t.ops().is_empty());
    let screen = t.screen();
    assert!(screen.contains("Allow everything"), "{screen}");
    t.key(KeyCode::Char('y'));
    assert_eq!(
        t.ops(),
        [Op::SetMode {
            mode: PermissionMode::AllowAll
        }]
    );
    // Up from the mode in use, Enter: plan.
    t.type_text("/mode ");
    t.key(KeyCode::Up);
    t.key(KeyCode::Enter);
    assert_eq!(
        t.ops().last(),
        Some(&Op::SetMode {
            mode: PermissionMode::Plan
        })
    );
}

#[test]
fn effort_lists_the_levels_the_model_accepts() {
    let mut t = T::new("effort", 100, 30);
    t.s.apply(&low_types::Event::ModelChanged {
        agents_off: None,
        inputs: None,
        model: ModelRef::new("anthropic", "claude-opus-5-5"),
        reasoning_control: Some(ReasoningControl::levels([
            ReasoningLevel::Low,
            ReasoningLevel::Medium,
            ReasoningLevel::High,
        ])),
        place: None,
        billing: None,
        price: None,
        vision: None,
    });
    t.type_text("/effort");
    t.key(KeyCode::Enter);
    let shot = t.shot("args-effort");
    let rows = t.menu_rows();
    let labels: Vec<&str> = rows
        .iter()
        .map(|r| r.trim_start_matches('›').split("  ").next().unwrap())
        .collect();
    assert_eq!(labels, ["Default", "Low", "Medium", "High"], "{shot}");
    assert!(rows[0].contains("current"));
    t.type_text("hi");
    t.key(KeyCode::Enter);
    assert_eq!(
        t.ops(),
        [Op::SetReasoning {
            level: Some(ReasoningLevel::High)
        }]
    );
}

#[test]
fn attach_lists_files_and_folders_as_they_are_typed() {
    let mut t = T::new("args-attach", 100, 30);
    let staged: Staged = Arc::default();
    t.s.set_files(Arc::new(Files(staged.clone())));
    let cwd = t._dir.0.clone();
    std::fs::create_dir_all(cwd.join("docs")).unwrap();
    std::fs::write(cwd.join("docs/inner.png"), b"x").unwrap();
    std::fs::write(cwd.join("shot.png"), vec![0u8; 3000]).unwrap();
    std::fs::write(cwd.join("screen.png"), b"x").unwrap();
    t.type_text("/attach ");
    let shot = t.shot("args-attach");
    assert!(shot.contains("/attach · choose a file to attach"), "{shot}");
    let rows = t.menu_rows();
    assert!(
        rows.iter()
            .any(|r| r.starts_with("›docs/") && r.contains("folder"))
    );
    assert!(
        rows.iter()
            .any(|r| r.starts_with("shot.png") && r.contains("3 KB"))
    );
    // Enter with nothing typed lists the tray, as `/attach` does.
    t.key(KeyCode::Enter);
    assert!(t.notes().last().unwrap().starts_with("No files attached."));
    // Typing filters; Tab puts a file in and lists again for the next one.
    t.type_text("/attach sh");
    let rows = t.menu_rows();
    assert_eq!(rows.len(), 1, "{rows:#?}");
    t.key(KeyCode::Tab);
    assert_eq!(t.s.draft(), "/attach shot.png ");
    assert!(t.screen().contains("choose a file to attach"));
    // Enter on a folder opens it; Enter on a file attaches what is typed with it.
    t.type_text("d");
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "/attach shot.png docs/");
    assert!(t.menu_rows()[0].starts_with("›inner.png"));
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "");
    t.wait_tray(2);
    let got: Vec<PathBuf> = staged.lock().unwrap().iter().map(|s| s.0.clone()).collect();
    assert_eq!(got, [cwd.join("shot.png"), cwd.join("docs/inner.png")]);
    // Its flags after `--`.
    t.type_text("/attach shot.png --pa");
    let rows = t.menu_rows();
    assert!(rows[0].starts_with("›--pages a-b"), "{rows:#?}");
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "/attach shot.png --pages ");
}

#[test]
fn free_text_shows_its_usage_and_lists_show_what_there_is() {
    let mut t = T::new("hint", 100, 30);
    t.type_text("/pin ");
    let shot = t.shot("args-pin");
    assert!(shot.contains("/pin · type the note"), "{shot}");
    assert!(
        shot.contains("/pin <text> · keep a note in mind for the rest of the session"),
        "{shot}"
    );
    assert!(shot.contains(low_view::slash::args::HINT_KEYS), "{shot}");
    t.type_text("run fmt");
    t.key(KeyCode::Enter);
    assert_eq!(
        t.ops(),
        [Op::Command {
            command: Command::Pin {
                text: "run fmt".into()
            }
        }]
    );
    // A user's command with an argument hint shows it.
    t.s.set_commands(vec![low_core::commands::UserCommand {
        name: "/review".into(),
        description: Some("review the diff".into()),
        argument_hint: Some("<file>".into()),
        body: "Review $ARGUMENTS".into(),
        file: PathBuf::from("review.md"),
    }]);
    t.type_text("/review ");
    assert!(t.screen().contains("/review <file> · review the diff"));
    // The mouse, the usage ranges, the theme with its preview, the files to take back.
    t.s.set_draft("/mouse ");
    let rows = t.menu_rows();
    assert!(rows[0].starts_with("›on  current"), "{rows:#?}");
    t.s.set_draft("/usage ");
    assert_eq!(t.menu_rows().len(), 5);
    t.s.set_draft("/theme ");
    let shot = t.shot("args-theme");
    let rows = t.menu_rows();
    assert!(
        rows[0].contains("low-dark  current") && rows[0].contains("Aa"),
        "{shot}"
    );
    assert!(
        rows[1].contains("low-light") && rows[1].contains("light"),
        "{shot}"
    );
    t.key(KeyCode::Down);
    t.key(KeyCode::Enter);
    assert_eq!(t.s.draft(), "");
    assert!(t.screen().contains("low-light") || t.notes().is_empty());
    t.s.set_draft("/detach ");
    assert_eq!(t.menu_rows(), ["No files are attached"]);
    // A command with no argument has no second stage.
    t.s.set_draft("/compact ");
    assert!(t.menu_rows().is_empty());
}

#[test]
fn the_choices_fit_a_small_terminal_and_a_click_runs_one() {
    let (mut t, _) = T::new("args-small", 80, 24).with_models(Some(rows()));
    t.type_text("/model ");
    let shot = t.shot("args-model-80x24");
    let rows = t.menu_rows();
    assert!((1..=8).contains(&rows.len()), "{shot}");
    assert!(shot.contains("/6 "), "the k/n counter: {shot}");
    // The wheel moves the choice; a click on a row runs it.
    let (x, y) = t.find("Claude Sonnet 5").unwrap();
    let sink = |op: Op| t.ops.borrow_mut().push(op);
    t.s.on_mouse(
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
        &sink,
    );
    assert_eq!(
        t.ops(),
        [Op::SetModel {
            model: ModelRef::new("anthropic", "claude-sonnet-5")
        }]
    );
    t.type_text("/model ");
    t.draw();
    let (x, y) = t.find("›Claude Opus").unwrap();
    let sink = |op: Op| t.ops.borrow_mut().push(op);
    t.s.on_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: x + 2,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
        &sink,
    );
    // The choice moved on from the one under the wheel.
    assert!(!t.screen().contains("›Claude Opus"), "{}", t.screen());
    // Tiny: nothing drawn, the keys still work.
    let (mut tiny, _) = T::new("args-tiny", 30, 8).with_models(Some(rows_now()));
    tiny.type_text("/mode ");
    tiny.screen();
    tiny.key(KeyCode::Down);
    tiny.key(KeyCode::Tab);
    assert_eq!(tiny.s.draft(), "/mode accept-edits ");
}

#[test]
fn the_choices_draw_in_ascii() {
    let (mut t, _) = T::new("args-ascii", 100, 30).with_models(Some(rows()));
    t.s.set_ascii(true);
    t.type_text("/model ");
    let shot = t.shot("args-model-ascii");
    assert!(shot.contains("/model - choose a model"), "{shot}");
    assert!(shot.contains("up/down move - Enter runs"), "{shot}");
    let menu: String = t.menu_rows().join("\n");
    assert!(menu.contains(">Claude Opus 5.5  current"), "{menu}");
    assert!(menu.is_ascii(), "{menu}");
}
