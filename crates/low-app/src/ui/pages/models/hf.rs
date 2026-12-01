//! "Add a model from Hugging Face" (ui-spec.md 6.5, `low_view::app::hf`): a dialog that
//! says what it is for and where the address comes from. The address field (the whole
//! width, a long link scrolls inside it), a line under it that follows what is typed and
//! the lookup ([`ModelsState::hf_check`]), then where to find an address, an example, that
//! only GGUF models run, and how to paste. "Look up" lists the repository's files; once
//! they are there the help gives way to the file table, and the main action becomes
//! "Download <size>" of the picked file.
//!
//! Discover's "Add from Hugging Face…" and the Library's "Add a model" tile open it; the
//! Library's adds "Add a .gguf file…" to its actions.

use super::{ModelsUi, catalog, text, wrapped};
use crate::ui::UiCache;
use crate::ui::a11y;
use crate::ui::theme::{Type, look_of};
use crate::ui::widgets::{
    Dialog, DialogAction, DialogOutcome, Spinner, TextField, dialog::DIALOG_MARGIN, scroll,
};
use egui::{Context, Id, Key, Modifiers, Sense, Ui, vec2};
use low_types::overview::RepoFile;
use low_view::app::hf::{HfCheck, HfTone};
use low_view::app::{AppModel, FileList, LOOKUP, ModelsAction, ModelsState, UiAction};
use low_view::{format, words};

/// The dialog's id salt.
pub const DIALOG: &str = "models-hf";
/// Wide enough for the file table; within the window ([`Dialog::width`]).
pub const WIDTH: f32 = 720.0;
/// Why "Look up" waits while the field is empty.
pub const EMPTY: &str = "Paste a Hugging Face address first.";
/// Why "Download" cannot be used on a file that is installed.
const INSTALLED: &str = "It is installed already.";
/// The file table is at most this high; it scrolls past it.
const TABLE_MAX_H: f32 = 360.0;
/// What the rest of the dialog takes of the window's height beside the table.
const AROUND_TABLE: f32 = 320.0;

/// What the dialog keeps while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HfDialog {
    /// The address field.
    pub text: String,
    /// Opened from the Library's tile: "Add a .gguf file…" is among its actions.
    pub from_library: bool,
}

/// Open the dialog, empty.
pub fn open(st: &mut ModelsUi, from_library: bool) {
    st.hf = Some(HfDialog {
        text: String::new(),
        from_library,
    });
}

/// The paste keys of this platform: ⌘V on macOS, Ctrl+V elsewhere.
pub fn paste_keys() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘V"
    } else {
        "Ctrl+V"
    }
}

/// The id of the address field, to give it focus.
pub fn field_id() -> Id {
    Id::unique((DIALOG, "field"))
}

/// The picked file of the looked-up repository, once its files are listed.
fn picked(s: &ModelsState) -> Option<&RepoFile> {
    match s.files.get(LOOKUP) {
        Some(FileList::Ready(f)) => s.picked(LOOKUP).and_then(|i| f.files.get(i)),
        _ => None,
    }
}

/// What the main action is now.
enum Main {
    LookUp,
    Download,
}

/// The dialog, while it is open.
pub fn show(ctx: &Context, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let s = &model.models;
    let st = cache.get::<ModelsUi>();
    let Some(d) = st.hf.as_mut() else {
        return;
    };
    let close = |st: &mut ModelsUi| {
        st.hf = None;
        Dialog::reset(ctx, DIALOG);
    };
    // Esc closes it at once: the field's own Esc would only undo the typing.
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        close(st);
        return;
    }
    let check = s.hf_check(&d.text);
    let file = matches!(check, HfCheck::Found(..))
        .then(|| picked(s))
        .flatten();
    let (main_kind, main) = match (&check, file) {
        (HfCheck::Found(..), Some(f)) => {
            let label = words::fill(words::DOWNLOAD_SIZE, &[("size", &format::bytes(f.size))]);
            let a = DialogAction::main(label);
            let a = if catalog::file_installed(s, &f.label) {
                a.disabled(INSTALLED)
            } else {
                a
            };
            (Main::Download, a)
        }
        (HfCheck::Found(..), None) => (
            Main::Download,
            DialogAction::main(words::DOWNLOAD).disabled(words::HF_PICK),
        ),
        (c, _) => {
            let a = DialogAction::main(a11y::hf::LOOK_UP);
            let a = match c {
                _ if c.can_look_up() => a,
                HfCheck::Empty => a.disabled(EMPTY),
                HfCheck::NotAddress => a.disabled(words::HF_NOT_ADDRESS),
                _ => a.disabled(words::HF_LOOKING),
            };
            (Main::LookUp, a)
        }
    };
    let main_disabled = main.disabled.is_some();
    // Enter in the field with nothing to run does nothing (the dialog would fall back to
    // Cancel, its other default, and close).
    let in_field = ctx.memory(|m| m.focused()).is_none_or(|f| f == field_id());
    if main_disabled && in_field {
        ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    }
    let mut dialog = Dialog::new(DIALOG, a11y::hf::DIALOG)
        .text(words::HF_WHAT)
        .width(WIDTH)
        .action(DialogAction::cancel(words::CANCEL));
    let mut gguf = None;
    if d.from_library {
        dialog = dialog.action(DialogAction::other(a11y::hf::ADD_GGUF));
        gguf = Some(1);
    }
    let main_at = gguf.map_or(1, |g| g + 1);
    dialog = dialog.action(main);
    let table_h = (ctx.content_rect().height() - 2.0 * DIALOG_MARGIN - AROUND_TABLE)
        .clamp(120.0, TABLE_MAX_H);
    let found = matches!(check, HfCheck::Found(..));
    let outcome = dialog.show(ctx, |ui| {
        ui.add(
            TextField::new(&mut d.text, a11y::hf::FIELD)
                .labelled()
                .placeholder(words::HF_PLACEHOLDER)
                .id(field_id()),
        );
        // What is typed now, not what the frame began with.
        status(ui, &s.hf_check(&d.text));
        if found {
            let c = look_of(ui.ctx()).colors();
            text(ui, words::HF_PICK, Type::Small, c.text_muted);
            let area = egui::ScrollArea::vertical()
                .id_salt("models-hf-files")
                .max_height(table_h);
            scroll::show(ui, area, |ui| {
                catalog::files(ui, s, LOOKUP, None, out);
            });
        } else {
            help(ui);
        }
    });
    let spec = check.address().map(|a| a.spec.clone());
    match outcome {
        None => {}
        Some(DialogOutcome::Cancelled) => close(st),
        Some(DialogOutcome::Action(i)) if Some(i) == gguf => {
            out.push(UiAction::Models(ModelsAction::AddFile));
            close(st);
        }
        Some(DialogOutcome::Action(i)) if i == main_at => match main_kind {
            Main::LookUp => {
                if let Some(spec) = spec {
                    out.push(UiAction::Models(ModelsAction::LookUp(spec)));
                }
                // The field keeps the focus, to change the address or press Enter again.
                ctx.memory_mut(|m| m.request_focus(field_id()));
            }
            Main::Download => {
                if let (Some(spec), Some(f)) = (spec, file) {
                    out.push(UiAction::Models(ModelsAction::Download {
                        spec,
                        file: Some(f.label.clone()),
                    }));
                }
                close(st);
            }
        },
        Some(DialogOutcome::Action(_)) => {}
    }
}

/// The line under the field: empty, not an address, the address read, looking it up, why
/// the lookup failed, or the files found. It keeps its height while empty.
fn status(ui: &mut Ui, check: &HfCheck) {
    let look = look_of(ui.ctx());
    let c = look.colors();
    let line = check.line();
    if line.is_empty() {
        ui.allocate_exact_size(
            vec2(ui.available_width(), look.line(Type::Small)),
            Sense::hover(),
        );
        return;
    }
    match check.tone() {
        HfTone::Busy => {
            ui.horizontal(|ui| {
                ui.add(Spinner::row());
                text(ui, &line, Type::Small, c.text_muted);
            });
        }
        tone => {
            let ink = match tone {
                HfTone::Good => c.success,
                HfTone::Problem => c.error,
                _ => c.text_muted,
            };
            wrapped(ui, &line, Type::Small, ink);
        }
    }
}

/// Where an address comes from, an example, that only GGUF models run, how to paste.
fn help(ui: &mut Ui) {
    let look = look_of(ui.ctx());
    let c = look.colors();
    ui.add_space(look.tokens().space.sp4);
    wrapped(ui, words::HF_WHERE, Type::Small, c.text_muted);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = look.tokens().space.sp2;
        text(ui, words::HF_FOR_EXAMPLE, Type::Small, c.text_muted);
        text(ui, words::HF_EXAMPLE_LINK, Type::CodeSmall, c.text_muted);
        text(ui, words::HF_EXAMPLE_NAME, Type::CodeSmall, c.text_muted);
    });
    wrapped(ui, words::HF_GGUF_ONLY, Type::Small, c.text_muted);
    let paste = words::fill(words::HF_PASTE, &[("keys", paste_keys())]);
    text(ui, &paste, Type::Small, c.text_muted);
}
