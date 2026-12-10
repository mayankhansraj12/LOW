//! The gallery: every component of ui-spec.md 5.2 to 5.16 in every state, side by side
//! (12.2). It is the fixture of `tests/widgets.rs`, which drives it headless, and the place
//! screen packages copy from. States that need a pointer or keyboard (hover, pressed,
//! focused) are shown with a forced [`Preview`] next to the live component.

use super::*;
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{Fit, Type, look};
use egui::{Key, KeyboardShortcut, Modifiers, Response, Sense, Ui, vec2};
use rows::{FileChange, Leading};

/// What the gallery's components change, and what was done with them.
pub struct Gallery {
    /// Every activation, in order: "clicked Save", "chose Plan", "toggled Reduce motion".
    pub log: Vec<String>,
    /// The status line's spinner turns (off: the gallery is still).
    pub turning: bool,
    /// A local model reads the prompt: the turning spinner steps 4 times a second.
    pub reading: bool,
    pub view: usize,
    pub manager_view: usize,
    pub tab: usize,
    pub mode: usize,
    pub model: usize,
    pub effort: usize,
    pub language: usize,
    pub add_choice: Option<usize>,
    pub more_choice: Option<usize>,
    pub row_choice: Option<usize>,
    pub sidebar: bool,
    pub inspector: bool,
    pub reduce_motion: bool,
    pub checked: bool,
    pub select_all: bool,
    pub rewind: usize,
    pub source: usize,
    pub api_key: String,
    pub window: String,
    pub search: String,
    pub secret: String,
    pub config_path: String,
    pub notes: String,
    pub max_tokens: i64,
    pub shortcut: Option<KeyboardShortcut>,
    pub reasoning_open: bool,
    pub project_open: bool,
    pub notify: bool,
    pub dialog_open: bool,
    pub dialog_outcome: Option<DialogOutcome>,
    /// The rows of the windowed list laid out in the last frame.
    pub log_rows: std::ops::Range<usize>,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            log: Vec::new(),
            turning: false,
            reading: false,
            view: 0,
            manager_view: 0,
            tab: 0,
            mode: 1,
            model: 1,
            effort: 3,
            language: 0,
            add_choice: None,
            more_choice: None,
            row_choice: None,
            sidebar: true,
            inspector: false,
            reduce_motion: false,
            checked: true,
            select_all: false,
            rewind: 0,
            source: 0,
            api_key: String::new(),
            window: "200000".into(),
            search: String::new(),
            secret: "sk-ant-gallery".into(),
            config_path: "~/.config/low/config.toml".into(),
            notes: String::new(),
            max_tokens: 4096,
            shortcut: Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::B)),
            reasoning_open: false,
            project_open: true,
            notify: true,
            dialog_open: false,
            dialog_outcome: None,
            log_rows: 0..0,
        }
    }
}

/// The modes of the permission mode picker, with their descriptions (ui-spec.md 5.17).
pub const MODES: [(&str, &str); 4] = [
    ("Plan", "Read-only. LOW proposes, you decide."),
    ("Ask", "Edits and commands ask first."),
    (
        "Accept edits",
        "Edits inside the project run. Commands still ask.",
    ),
    ("Auto", "Everything runs except high-risk actions."),
];

/// Fourteen languages: a menu long enough for its filter field.
pub const LANGUAGES: [&str; 14] = [
    "Bash",
    "C",
    "C++",
    "Go",
    "Haskell",
    "Java",
    "JavaScript",
    "Kotlin",
    "Lua",
    "Python",
    "Ruby",
    "Rust",
    "Swift",
    "TypeScript",
];

fn heading(ui: &mut Ui, text: &str) {
    let look = look(ui);
    let c = look.colors();
    ui.add_space(look.tokens().space.sp16);
    let g = look.layout(ui.ctx(), text, Type::Heading, c.text_strong, Fit::Extend);
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, c.text_strong);
    let text = text.to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &text));
    ui.add_space(look.tokens().space.sp8);
}

fn row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = look(ui).tokens().space.sp8;
        add(ui);
    });
    ui.add_space(look(ui).tokens().space.sp8);
}

impl Gallery {
    fn clicked(&mut self, resp: &Response, what: &str) {
        if resp.clicked() {
            self.log.push(format!("clicked {what}"));
        }
    }

    /// Draw the gallery.
    pub fn show(&mut self, ui: &mut Ui) {
        let look = look(ui);
        let t = look.tokens();
        ui.spacing_mut().item_spacing.y = t.space.sp4;
        self.buttons(ui);
        self.icon_buttons(ui);
        self.marks(ui);
        self.segmented_and_tabs(ui);
        self.pickers(ui);
        self.fields(ui);
        self.toggles(ui);
        self.chips(ui);
        self.status(ui);
        self.progress(ui);
        self.rows(ui);
        self.files(ui);
        self.surfaces(ui);
    }

    /// Attached files (ui-spec.md 5.26): the composer's tile in each state, and the
    /// transcript's card, ready and gone.
    fn files(&mut self, ui: &mut Ui) {
        use low_types::{FileKind, FileState};
        heading(ui, "Attached files");
        row(ui, |ui| {
            let t = FileTile::new(
                "screenshot.png",
                "1456 × 819 · 412 KB · ≈ 1.6K tok",
                FileKind::Image,
            )
            .show(ui);
            self.clicked(&t.tile, "screenshot.png");
            self.clicked(&t.remove, "Remove screenshot.png");
            FileTile::new("report.pdf", "PDF · 12 pages · ≈ 41K tok", FileKind::Pdf)
                .preview(Preview::Hover)
                .show(ui);
            FileTile::new(
                "notes.md",
                "Markdown · 212 lines · ≈ 2.4K tok",
                FileKind::Text,
            )
            .preview(Preview::Focus)
            .show(ui);
        });
        row(ui, |ui| {
            FileTile::new("huge.pdf", "", FileKind::Pdf)
                .state(TileState::Reading {
                    done: Some(37),
                    total: Some(120),
                })
                .show(ui);
            FileTile::new("manual.pdf", "PDF · 212 pages · ≈ 310K tok", FileKind::Pdf)
                .state(TileState::Choice)
                .short("too long for this chat")
                .show(ui);
            FileTile::new(
                "quarterly-report-final-v3.pdf",
                "1456 × 819",
                FileKind::Image,
            )
            .state(TileState::Refused)
            .short("this model does not read images")
            .show(ui);
        });
        row(ui, |ui| {
            let r = FileCard::new("report.pdf", "PDF · 12 pages · as text", FileKind::Pdf).show(ui);
            self.clicked(&r, "report.pdf card");
            FileCard::new("brief.docx", "Word document", FileKind::Doc)
                .gone(Some(FileState::Removed))
                .show(ui);
        });
    }

    fn buttons(&mut self, ui: &mut Ui) {
        heading(ui, "Buttons");
        let ctrl = |k| {
            Keys::of_os(
                KeyboardShortcut::new(Modifiers::COMMAND, k),
                egui::os::OperatingSystem::Nix,
            )
        };
        row(ui, |ui| {
            let r = ui.add(Button::new("Save"));
            self.clicked(&r, "Save");
            ui.add(Button::new("Save, hover").preview(Preview::Hover));
            ui.add(Button::new("Save, pressed").preview(Preview::Pressed));
            ui.add(Button::new("Save, focused").preview(Preview::Focus));
            ui.add(Button::new("Save, disabled").disabled("Nothing to save"));
            ui.add(Button::new("Test").loading(true));
            ui.add(Button::new("Test again").loading(false));
        });
        row(ui, |ui| {
            let r = ui.add(
                Button::new(names::ALLOW_ONCE)
                    .primary()
                    .keycap(ctrl(Key::Enter)),
            );
            self.clicked(&r, names::ALLOW_ONCE);
            ui.add(
                Button::new("Primary, hover")
                    .primary()
                    .preview(Preview::Hover),
            );
            ui.add(
                Button::new("Primary, pressed")
                    .primary()
                    .preview(Preview::Pressed),
            );
            ui.add(Button::new("Primary, disabled").primary().enabled(false));
            let r = ui.add(Button::new("Discard").ghost());
            self.clicked(&r, "Discard");
            ui.add(Button::new("Ghost, hover").ghost().preview(Preview::Hover));
            ui.add(Button::new("Ghost, disabled").ghost().enabled(false));
        });
        row(ui, |ui| {
            let r = ui.add(Button::new(names::STOP_TURN).danger().keycap(Key::Escape));
            self.clicked(&r, names::STOP_TURN);
            ui.add(
                Button::new("Danger, hover")
                    .danger()
                    .preview(Preview::Hover),
            );
            ui.add(Button::new("Danger, disabled").danger().enabled(false));
            ui.add(Button::new("Revert all files").danger_solid().in_dialog());
            ui.add(
                Button::new("Solid, pressed")
                    .danger_solid()
                    .preview(Preview::Pressed),
            );
            let r = ui.add(Button::new(names::ALLOW_FOR_SESSION).menu());
            let always = [
                MenuEntry::item("For this session"),
                MenuItem::new("For this project")
                    .description("Saved to .low/settings.toml")
                    .into(),
            ];
            if let Some(k) = Menu::new(&always)
                .name(names::ALLOW_FOR_SESSION)
                .show(ui, &r)
            {
                self.log
                    .push(format!("chose {k} of Allow for this session"));
            }
        });
        row(ui, |ui| {
            ui.add(Button::new("Small").small());
            ui.add(Button::new("Medium"));
            ui.add(Button::new("Large").large());
            let r = ui.add(
                Button::new(names::NEW_SESSION)
                    .icon(Icon::Plus)
                    .keycap(ctrl(Key::N)),
            );
            self.clicked(&r, names::NEW_SESSION);
        });
        // Tab goes from First to Third: Second is disabled.
        row(ui, |ui| {
            let r = ui.add(Button::new("First"));
            self.clicked(&r, "First");
            ui.add(Button::new("Second").disabled("Not now"));
            let r = ui.add(Button::new("Third"));
            self.clicked(&r, "Third");
        });
    }

    fn icon_buttons(&mut self, ui: &mut Ui) {
        heading(ui, "Icon buttons");
        let ctrl = |m: Modifiers, k| {
            Keys::of_os(KeyboardShortcut::new(m, k), egui::os::OperatingSystem::Nix)
        };
        row(ui, |ui| {
            let r = ui.add(
                IconButton::new(Icon::Sidebar, names::SIDEBAR)
                    .toggled(self.sidebar)
                    .shortcut(ctrl(Modifiers::COMMAND, Key::B)),
            );
            if r.clicked() {
                self.sidebar = !self.sidebar;
                self.log.push("toggled Sidebar".into());
            }
            let r = ui.add(
                IconButton::new(Icon::Inspector, names::INSPECTOR)
                    .toggled(self.inspector)
                    .shortcut(ctrl(Modifiers::COMMAND | Modifiers::SHIFT, Key::B)),
            );
            if r.clicked() {
                self.inspector = !self.inspector;
                self.log.push("toggled Inspector".into());
            }
            ui.add(IconButton::new(Icon::Copy, "Copy, hover").preview(Preview::Hover));
            ui.add(IconButton::new(Icon::Copy, "Copy, pressed").preview(Preview::Pressed));
            ui.add(IconButton::new(Icon::Copy, "Copy, focused").preview(Preview::Focus));
            ui.add(IconButton::new(Icon::Trash, "Delete").disabled("Stop the turn first"));
            ui.add(IconButton::new(Icon::Close, "Close panel").small());
            let r = ui.add(IconButton::new(Icon::More, names::MORE_ACTIONS).menu());
            let entries = [
                MenuItem::new("Copy").icon(Icon::Copy).into(),
                MenuItem::new("Rename").icon(Icon::Edit).into(),
                MenuItem::new("Archive")
                    .icon(Icon::Archive)
                    .disabled("Running")
                    .into(),
                MenuEntry::Separator,
                MenuItem::new("Delete...")
                    .icon(Icon::Trash)
                    .destructive()
                    .into(),
            ];
            if let Some(k) = Menu::new(&entries).name(names::MORE_ACTIONS).show(ui, &r) {
                self.more_choice = Some(k);
                self.log.push(format!("chose {k} of More actions"));
            }
            let r = ui.add(IconButton::new(Icon::Plus, names::ADD).menu());
            let add = [
                MenuItem::new("Mention a file")
                    .keys(Keys::words(&["@"]))
                    .into(),
                MenuItem::new("Command").keys(Keys::words(&["/"])).into(),
                MenuItem::new("Remember a note in LOW.md")
                    .keys(Keys::words(&["#"]))
                    .into(),
            ];
            if let Some(k) = Menu::new(&add).name(names::ADD).above().show(ui, &r) {
                self.add_choice = Some(k);
                self.log.push(format!("chose {k} of Add"));
            }
        });
    }

    fn marks(&mut self, ui: &mut Ui) {
        heading(ui, "Icons and glyphs");
        let look = look(ui);
        let c = look.colors();
        let t = look.tokens();
        row(ui, |ui| {
            for icon in Icon::ALL {
                let (r, _) = ui.allocate_exact_size(
                    vec2(t.size.fixed.icon, t.size.fixed.icon),
                    Sense::hover(),
                );
                icons::paint(ui.painter(), icon, r.center(), t.size.fixed.icon, c.text);
            }
        });
        row(ui, |ui| {
            for glyph in Glyph::ALL {
                let (r, _) = ui.allocate_exact_size(
                    vec2(t.size.fixed.icon, t.size.fixed.icon),
                    Sense::hover(),
                );
                icons::paint(
                    ui.painter(),
                    glyph,
                    r.center(),
                    t.size.fixed.status_glyph,
                    c.text,
                );
            }
        });
    }

    fn segmented_and_tabs(&mut self, ui: &mut Ui) {
        heading(ui, "Segmented controls and tabs");
        row(ui, |ui| {
            let r = ui.add(Segmented::new(
                names::VIEW,
                &mut self.view,
                [("Rich", Icon::Chat), ("Terminal", Icon::Terminal)],
            ));
            if r.changed() {
                self.log.push(format!("view {}", self.view));
            }
            ui.add(Segmented::new(
                names::LOCAL_MODELS_VIEW,
                &mut self.manager_view,
                [
                    Segment::new(names::LIBRARY).count(3),
                    Segment::new(names::DISCOVER),
                    Segment::new(names::ACTIVITY).count(1),
                ],
            ));
            let mut v = 1;
            ui.add(
                Segmented::new("Segmented, focused", &mut v, ["One", "Two"])
                    .preview(Preview::Focus),
            );
        });
        let tabs = [
            Tab::new("Review").icon(Icon::Diff).badge(Badge::count(2)),
            Tab::new("Plan")
                .icon(Icon::Plan)
                .badge(Badge::text("3 of 5").accent()),
            Tab::new("Context").icon(Icon::Context),
            Tab::new("Model").icon(Icon::Chip),
        ];
        let r = ui.add(Tabs::new(names::INSPECTOR, &mut self.tab, tabs).header_band());
        if r.changed() {
            self.log.push(format!("tab {}", self.tab));
        }
        let label = ["Review", "Plan", "Context", "Model"][self.tab.min(3)];
        Tabs::panel(ui, label, |ui| {
            let look = look(ui);
            let g = look.layout(
                ui.ctx(),
                format!("The {label} tab"),
                Type::Small,
                look.colors().text_muted,
                Fit::Extend,
            );
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, look.colors().text_muted);
        });
        let mut narrow = 0;
        let narrow_tabs = [
            Tab::new("Changes, narrow").icon(Icon::Diff),
            Tab::new("Plan, narrow").icon(Icon::Plan),
        ];
        ui.add(Tabs::new("Narrow inspector", &mut narrow, narrow_tabs).icons_only(true));
    }

    fn pickers(&mut self, ui: &mut Ui) {
        heading(ui, "Pickers and menus");
        let modes: Vec<MenuEntry> = MODES
            .iter()
            .map(|(m, d)| MenuItem::new(*m).description(*d).into())
            .chain([MenuEntry::note("Shift+Tab cycles")])
            .collect();
        let models = [
            MenuEntry::head("On this computer"),
            MenuItem::new("bonsai-2.5-27b").value("Ready").into(),
            MenuItem::new("qwen-coder-14b").value("Stopped").into(),
            MenuEntry::head("Cloud"),
            MenuItem::new("claude-opus-5-5").into(),
            MenuEntry::Separator,
            MenuEntry::item("Manage models"),
        ];
        let efforts: Vec<MenuEntry> = [
            "Default",
            "Off",
            "Low",
            "Medium",
            "High",
            "Extra high",
            "Max",
        ]
        .into_iter()
        .map(MenuEntry::item)
        .chain([MenuEntry::note(
            "The model re-reads the conversation: about 2.5 min",
        )])
        .collect();
        let languages: Vec<MenuEntry> = LANGUAGES.iter().map(|l| MenuEntry::item(*l)).collect();
        row(ui, |ui| {
            let tone = match self.mode {
                0 => picker::Tone::Accent,
                2 => picker::Tone::Warning,
                3 => picker::Tone::Error,
                _ => picker::Tone::Text,
            };
            let label = MODES[self.mode.min(3)].0;
            let r = ui.add(
                Picker::new(names::PERMISSION_MODE, label, &modes, &mut self.mode)
                    .icon(Icon::Shield)
                    .tone(tone),
            );
            if r.changed() {
                self.log
                    .push(format!("chose {}", MODES[self.mode.min(3)].0));
            }
            let model = match &models[self.model] {
                MenuEntry::Item(i) => i.label.to_string(),
                _ => String::new(),
            };
            let r =
                ui.add(Picker::new(names::MODEL, model, &models, &mut self.model).icon(Icon::Chip));
            if r.changed() {
                self.log.push(format!("model {}", self.model));
            }
            let effort = match &efforts[self.effort] {
                MenuEntry::Item(i) => format!("Effort: {}", i.label.to_lowercase()),
                _ => String::new(),
            };
            ui.add(
                Picker::new(names::REASONING_EFFORT, effort, &efforts, &mut self.effort).above(),
            );
            let mut v = 0;
            ui.add(Picker::new("Picker, hover", "Hover", &efforts, &mut v).preview(Preview::Hover));
            ui.add(
                Picker::new("Picker, disabled", "Disabled", &efforts, &mut v).disabled("Not now"),
            );
            ui.add(
                Picker::new("Model, empty", "", &efforts, &mut v)
                    .icon(Icon::Chip)
                    .placeholder("Choose a model"),
            );
        });
        row(ui, |ui| {
            let label = LANGUAGES[self.language];
            let r =
                ui.add(Picker::new("Language", label, &languages, &mut self.language).outlined());
            if r.changed() {
                self.log.push(format!("language {label}"));
            }
            let mut v = 0;
            ui.add(
                Picker::new("Outlined, input height", "Ubuntu", &languages, &mut v)
                    .outlined_input(),
            );
        });
    }

    fn fields(&mut self, ui: &mut Ui) {
        heading(ui, "Text fields");
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = look(ui).tokens().space.sp16;
            ui.vertical(|ui| {
                ui.set_width(260.0);
                ui.add(
                    TextField::new(&mut self.api_key, "API key")
                        .labelled()
                        .placeholder("sk-ant-...")
                        .help("Kept in the keychain, never in config.toml."),
                );
                ui.add(
                    TextField::new(&mut self.window, "Context window")
                        .labelled()
                        .error(Some("Above the model's 131072 tokens")),
                );
                ui.add(
                    TextField::new(&mut self.search, names::SEARCH_SESSIONS)
                        .search()
                        .placeholder("Search sessions"),
                );
            });
            ui.vertical(|ui| {
                ui.set_width(260.0);
                ui.add(
                    TextField::new(&mut self.secret, "Anthropic key")
                        .secret()
                        .labelled(),
                );
                ui.add(
                    TextField::new(&mut self.config_path, "Config file")
                        .read_only()
                        .labelled(),
                );
                let mut off = "Locked".to_string();
                ui.add(
                    TextField::new(&mut off, "Disabled field")
                        .enabled(false)
                        .labelled(),
                );
                let mut focused = "Focused".to_string();
                ui.add(TextField::new(&mut focused, "Field, focused").preview(Preview::Focus));
            });
            ui.vertical(|ui| {
                ui.set_width(260.0);
                ui.add(
                    TextField::new(&mut self.notes, "Notes")
                        .multiline(3)
                        .placeholder("A note for LOW.md"),
                );
                ui.add(
                    NumberField::new(&mut self.max_tokens, "Max tokens")
                        .unit("tokens")
                        .range(1..=131_072)
                        .labelled(),
                );
                let mut replace = false;
                ui.add(
                    ShortcutField::new(&mut self.shortcut, "Toggle sidebar shortcut")
                        .conflict(None::<&str>, &mut replace),
                );
            });
        });
    }

    fn toggles(&mut self, ui: &mut Ui) {
        heading(ui, "Toggles, checkboxes, radios");
        row(ui, |ui| {
            let r = ui.add(Toggle::new(&mut self.reduce_motion, "Reduce motion"));
            if r.changed() {
                self.log.push("toggled Reduce motion".into());
            }
            let mut on = true;
            ui.add(Toggle::new(&mut on, "Toggle, focused").preview(Preview::Focus));
            let mut off = false;
            ui.add(Toggle::new(&mut off, "Toggle, disabled").enabled(false));
            let r = ui.add(Checkbox::new(&mut self.checked, "Checked"));
            if r.changed() {
                self.log.push("toggled Checked".into());
            }
            let mixed = !self.select_all;
            ui.add(Checkbox::new(&mut self.select_all, "Select all").mixed(mixed));
            let mut c = false;
            ui.add(Checkbox::new(&mut c, "Checkbox, disabled").enabled(false));
            ui.add(Radio::new(true, "Radio, on"));
            ui.add(Radio::new(false, "Radio, off"));
        });
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = look(ui).tokens().space.sp32;
            let r = ui.add(
                RadioGroup::new(
                    "Rewind",
                    &mut self.rewind,
                    ["Conversation and files", "Conversation only", "Files only"],
                )
                .disable(2),
            );
            if r.changed() {
                self.log.push(format!("rewind {}", self.rewind));
            }
            ui.vertical(|ui| {
                ui.set_width(360.0);
                let cards = vec![
                    RadioCard::new("On this computer", "A local model: private, no account.")
                        .icon(Icon::Laptop),
                    RadioCard::new("Cloud API key", "Anthropic, OpenAI, OpenRouter or Venice.")
                        .icon(Icon::Cloud),
                    RadioCard::new("A server I run", "llama-server, Ollama or another.")
                        .icon(Icon::Server),
                ];
                ui.add(RadioCard::group(
                    "Where models run",
                    &mut self.source,
                    cards,
                ));
            });
        });
    }

    fn chips(&mut self, ui: &mut Ui) {
        heading(ui, "Chips, badges, keycaps");
        row(ui, |ui| {
            ui.add(Chip::new("Environment"));
            ui.add(Chip::new("MIT").quiet());
            ui.add(Chip::new("Suggested").accent().glyph(Glyph::Dot));
            ui.add(Chip::new("Outside the project").warn().icon(Icon::Alert));
            ui.add(FitChip::Fits);
            ui.add(FitChip::Tight);
            ui.add(FitChip::TooBig);
            ui.add(FitChip::Checking);
            ui.add(FitChip::Unknown);
            let r = ui.add(Chip::file("src/lexer.rs:40-52"));
            self.clicked(&r, "src/lexer.rs:40-52");
            ui.add(Chip::new("64K").preset().selected(true));
            ui.add(Chip::new("128K").preset());
            ui.add(Chip::new("32K").preset().preview(Preview::Hover));
        });
        row(ui, |ui| {
            ui.add(Badge::count(2));
            ui.add(Badge::count(120));
            ui.add(Badge::text("3 of 5").accent());
            ui.add(Badge::count(1).warning());
            ui.add(Keycap::new(Keys::words(&["Ctrl", "K"])));
            ui.add(Keycap::new(Key::ArrowUp));
            ui.add(Keycap::new(Key::Escape));
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        heading(ui, "Status glyphs and the spinner");
        let look = look(ui);
        row(ui, |ui| {
            for s in SessionState::ALL {
                ui.add(StatusGlyph::session(s));
            }
            for s in [
                status::ToolState::Running,
                status::ToolState::WaitingForApproval,
                status::ToolState::Done,
                status::ToolState::Failed,
                status::ToolState::Stopped,
            ] {
                ui.add(StatusGlyph::tool(s, &look));
            }
        });
        row(ui, |ui| {
            ui.add(Spinner::row());
            ui.add(Spinner::large());
            if self.turning {
                ui.add(Spinner::status_line().reading(self.reading));
            }
        });
    }

    fn progress(&mut self, ui: &mut Ui) {
        heading(ui, "Progress and memory");
        ui.vertical(|ui| {
            ui.set_width(420.0);
            ui.add(
                ProgressBar::new("Download of bonsai-2.5-27b", 0.62)
                    .facts("2.1 of 3.4 GB · 14 MB/s · about 4 min left"),
            );
            ui.add(ProgressBar::new("Reading the prompt", 0.4).thin());
            ui.add(ProgressBar::new("Paused download", 0.3).paused(true));
            ui.add(ProgressBar::new("Failed download", 0.8).failed(true));
            let parts = MemoryParts {
                weights: 5530,
                kv_cache: 2150,
                compute: 410,
                budget: 10854,
            };
            ui.add(FitBar::new(parts));
            ui.add(FitBar::plan(
                MemoryParts {
                    weights: 2400,
                    kv_cache: 700,
                    compute: 200,
                    budget: 10854,
                },
                "would use 3.2 of 10.6 GB at 64K context",
            ));
            ui.add(FitBar::new(MemoryParts {
                weights: 9000,
                kv_cache: 2000,
                compute: 470,
                budget: 10854,
            }));
            LoadSequence::new("bonsai-2.5-27b")
                .stage(Some(low_types::LoadStage::Weights), None, None)
                .detail(" · needs 7.9 of 10.6 GB")
                .show(ui);
            ui.horizontal(|ui| {
                ui.add(
                    StatTile::new("Cost", Some("$4.12"))
                        .note("12 sessions", "3 models")
                        .selector(true)
                        .width(160.0),
                );
                ui.add(
                    StatTile::new("Cache", None::<&str>)
                        .note("No cached reads", "")
                        .width(160.0),
                );
            });
            let parts = [
                StackedPart::new("System", 4200.0, "4.2K"),
                StackedPart::new("Tools", 3100.0, "3.1K"),
                StackedPart::new("Messages", 9800.0, "9.8K").live(true),
            ];
            ui.add(StackedBar::new(&parts).total(65_536.0));
            ui.add(StackedBar::new(&parts).row());
        });
    }

    fn rows(&mut self, ui: &mut Ui) {
        heading(ui, "Rows");
        let menu = [
            MenuEntry::item("Open"),
            MenuEntry::item("Rename"),
            MenuEntry::item("Copy resume command"),
            MenuEntry::item("Archive"),
            MenuEntry::Separator,
            MenuItem::new("Delete...").destructive().into(),
        ];
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = look(ui).tokens().space.sp16;
            ui.vertical(|ui| {
                ui.set_width(280.0);
                let mut new_in = false;
                let mut project_menu = None;
                let r = ui.add(
                    ProjectRow::new("api-server", &mut self.project_open)
                        .sessions(4, 1)
                        .new_session(&mut new_in)
                        .menu(&menu, &mut project_menu),
                );
                if r.changed() {
                    self.log.push(format!("project open {}", self.project_open));
                }
                let mut closed = false;
                ui.add(
                    ProjectRow::new("docs-site", &mut closed)
                        .sessions(3, 0)
                        .missing(true),
                );
                let r = ui.add(
                    SessionRow::new(
                        "Fix flaky parser test",
                        SessionState::Running,
                        "Working · bonsai-2.5-27b",
                        "now",
                    )
                    .project("api-server")
                    .selected(true)
                    .menu(&menu, &mut self.row_choice),
                );
                self.clicked(&r, "Fix flaky parser test");
                ui.add(
                    SessionRow::new(
                        "Add retry to the client",
                        SessionState::NeedsApproval,
                        "Needs approval · edit src/client.rs",
                        "2m",
                    )
                    .project("api-server")
                    .detail(Some("edit src/client.rs")),
                );
                ui.add(SessionRow::new(
                    "Explain the build",
                    SessionState::Finished,
                    "Finished · 6 files changed",
                    "18m",
                ));
                ui.add(SessionRow::new(
                    "Bump dependencies",
                    SessionState::Failed,
                    "Failed · model ran out of memory",
                    "2h",
                ));
                ui.add(
                    SessionRow::new(
                        "Draft release notes",
                        SessionState::Idle,
                        "bonsai-2.5-27b · 4 turns",
                        "3d",
                    )
                    .preview(Preview::Hover),
                );
                ui.add(ShowMoreRow::new("Show 7 more"));
                ui.add(NavRow::new(Icon::Chip, names::LOCAL_MODELS).badge(Badge::count(1)));
                ui.add(
                    NavRow::new(Icon::Settings, names::SETTINGS)
                        .selected(true)
                        .keycap(Keys::words(&["Ctrl", ","])),
                );
            });
            ui.vertical(|ui| {
                ui.set_width(420.0);
                let mut revert = false;
                let r = ui.add(
                    FileRow::new(
                        "src/parser/very/deep/folder/lexer.rs",
                        FileChange::Changed,
                        18,
                        4,
                    )
                    .reviewed(self.checked)
                    .revert(&mut revert),
                );
                self.clicked(&r, "lexer.rs");
                if revert {
                    self.log.push("revert lexer.rs".into());
                }
                ui.add(FileRow::new("tests/parser.rs", FileChange::Created, 42, 0).selected(true));
                Card::new().show(ui, |ui| {
                    let r = SettingsRow::new("Notify when a session finishes")
                        .description("Only while LOW is in the background.")
                        .toggle(ui, &mut self.notify);
                    if r.changed() {
                        self.log.push("toggled notify".into());
                    }
                    Card::separator(ui);
                    let languages: Vec<MenuEntry> =
                        LANGUAGES.iter().map(|l| MenuEntry::item(*l)).collect();
                    let mut v = 11;
                    SettingsRow::new("Default language")
                        .description("For new code blocks.")
                        .show(ui, |ui| {
                            ui.add(
                                Picker::new("Default language", "Rust", &languages, &mut v)
                                    .outlined(),
                            );
                        });
                    Card::separator(ui);
                    let r = ListRow::new("bonsai-2.5-27b-Q4_K_M.gguf")
                        .subtitle("7.9 GB · fits")
                        .leading(Leading::Radio(true))
                        .show(ui, |ui| {
                            ui.add(FitChip::Fits);
                        });
                    self.clicked(&r, "bonsai file");
                    Card::separator(ui);
                    ListRow::new("qwen-coder-14b-Q8_0.gguf")
                        .subtitle("15.7 GB")
                        .leading(Leading::Radio(false))
                        .show(ui, |ui| {
                            ui.add(FitChip::TooBig);
                        });
                });
                let (resp, _) = Disclosure::new(names::REASONING, &mut self.reasoning_open)
                    .icon(Icon::Thought)
                    .detail("96 words")
                    .chevron_after()
                    .tool_row()
                    .show(ui, |ui| {
                        let look = look(ui);
                        let g = look.layout(
                            ui.ctx(),
                            "The parser reads one token too far.",
                            Type::Ui,
                            look.colors().thinking,
                            Fit::Extend,
                        );
                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        ui.painter().galley(r.min, g, look.colors().thinking);
                    });
                if resp.changed() {
                    self.log
                        .push(format!("reasoning open {}", self.reasoning_open));
                }
                let mut open = false;
                Disclosure::new("Server log", &mut open).show(ui, |_| ());
                // A windowed list: a thousand rows, only those in view laid out.
                let look = look(ui);
                let row_h = look.size.row;
                ui.allocate_ui(vec2(ui.available_width(), 4.0 * row_h), |ui| {
                    self.log_rows = VList::new("gallery-log", 1000, row_h).show(ui, |ui, i| {
                        let c = look.colors();
                        let g = look.layout_numbers(
                            ui.ctx(),
                            format!("line {i}"),
                            Type::CodeSmall,
                            c.text_muted,
                            Fit::Extend,
                        );
                        let (r, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                        ui.painter().galley(
                            super::text_pos(r.left(), r.center().y, g.size().y),
                            g,
                            c.text_muted,
                        );
                    });
                });
            });
        });
    }

    fn surfaces(&mut self, ui: &mut Ui) {
        heading(ui, "Toasts, banners, empty states, popovers, dialogs");
        let mut ignored = false;
        ui.add(
            Banner::new(
                BannerKind::Neutral,
                "Low-memory mode is on to leave room for the model.",
            )
            .dismiss(&mut ignored),
        );
        let mut open_providers = false;
        ui.add(
            Banner::new(
                BannerKind::Warning,
                "No model is set up yet, so sessions cannot answer.",
            )
            .button("Set up a model", &mut open_providers),
        );
        let mut retry = false;
        ui.add(Banner::new(BannerKind::Error, "The engine stopped.").button("Restart", &mut retry));
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = look(ui).tokens().space.sp16;
            ui.vertical(|ui| {
                let mut undo = false;
                let mut close = false;
                ui.add(
                    Toast::new(ToastKind::Info, "Archived Fix flaky parser test")
                        .action("Undo", &mut undo)
                        .close(&mut close),
                );
                ui.add(
                    Toast::new(ToastKind::Success, "Downloaded bonsai-2.5-27b")
                        .text("Ready to run on this computer."),
                );
                ui.add(
                    Toast::new(ToastKind::Warning, "Low on memory")
                        .text("The model leaves 0.6 GB for everything else."),
                );
                ui.add(
                    Toast::new(ToastKind::Error, "The download failed")
                        .text("The server closed the connection.")
                        .close(&mut close),
                );
                if undo {
                    self.log.push("toast Undo".into());
                }
            });
            ui.vertical(|ui| {
                ui.set_width(360.0);
                ui.add(Skeleton::lines(3));
                let mut new = false;
                let mut open = false;
                ui.add(
                    EmptyState::new("No session open")
                        .icon(Icon::Chat)
                        .text("Pick a session in the sidebar, or start a new one.")
                        .primary("Start a session", &mut new)
                        .secondary("Open a folder...", &mut open),
                );
                let r = ui.add(Button::new("Context breakdown"));
                Popover::new(&r, "Context").show(ui, |ui| {
                    ui.add(ProgressBar::new("Context used", 0.28));
                    ui.add(Button::new("Compact...").small());
                });
                let r = ui.add(Button::new("Revert all..."));
                if r.clicked() {
                    self.dialog_open = true;
                }
            });
        });
        if self.dialog_open {
            let outcome = Dialog::new("revert-all", "Revert all files?")
                .text("The 2 changed files go back to how they were before this session.")
                .destructive()
                .action(DialogAction::cancel("Cancel"))
                .action(DialogAction::main("Revert all"))
                .show(ui.ctx(), |_| ());
            if let Some(o) = outcome {
                self.dialog_open = false;
                self.dialog_outcome = Some(o);
                self.log.push(format!("dialog {o:?}"));
            }
        }
    }
}
