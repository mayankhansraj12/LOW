//! The rewind dialog (ui-spec.md 6.10): going back to an earlier message, undoing what came
//! after.
//!
//! ```text
//! Rewind to this message?
//! "The parser test tokens_after_comment fails about one…"
//! (o) Conversation and files
//! ( ) Conversation only
//! ( ) Files only
//! Files that will change
//!  [M] src/lexer.rs   +4 −18   restored
//!  [A] tests/lexer_peek.rs     deleted
//! Also undoes what 2 commands changed (5 files).
//! Messages after this one leave the conversation. …              [Cancel] [Rewind]
//! ```
//!
//! Under the files, the preview's notes (plan-windows-shell 2.4): what commands it also
//! undoes, the background commands it stops, what it cannot put back, that ignored files
//! stay and that git's history stays. "Conversation only" keeps the files, so only the
//! background commands' line is left (`low_view::app::review::rewind_notes`).
//!
//! Opening it asks which files a rewind would put back (`Op::RewindPreview`); "Rewind" sends
//! `Op::Rewind` with the flags of the chosen radio. It is opened from the transcript, the
//! composer and the palette, so the shell draws it with [`show`] every frame, whether the
//! inspector is open or not. The words are the macOS app's (`InspectorPrompts.swift`).

use super::{InspectorAction, revert, text, weighted};
use crate::ui::a11y::names;
use crate::ui::theme::{Fit, Type, look, look_of};
use crate::ui::widgets::{Button, Dialog, DialogAction, DialogOutcome, RadioGroup, Skeleton};
use egui::{Align, Context, Layout, Ui, vec2};
use low_types::{FileChangeSummary, ItemId, Op};
use low_view::AppState;

/// The id of the dialog.
const DIALOG: &str = "inspector-rewind";
/// The files listed before the list scrolls.
const VISIBLE_ROWS: usize = 6;

pub const TITLE: &str = "Rewind to this message?";
pub const NO_FILES: &str = "No files change.";
pub const ACTION: &str = "Rewind";
/// Why "Rewind" is disabled during a turn: its tooltip.
pub const STOP_FIRST: &str = "Stop the turn first";

/// The three choices, and the flags each sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RewindChoice {
    #[default]
    ConversationAndFiles,
    ConversationOnly,
    FilesOnly,
}

impl RewindChoice {
    pub const ALL: [RewindChoice; 3] = [
        RewindChoice::ConversationAndFiles,
        RewindChoice::ConversationOnly,
        RewindChoice::FilesOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RewindChoice::ConversationAndFiles => "Conversation and files",
            RewindChoice::ConversationOnly => "Conversation only",
            RewindChoice::FilesOnly => "Files only",
        }
    }

    /// `Op::Rewind`'s `conversation`.
    pub fn conversation(self) -> bool {
        self != RewindChoice::FilesOnly
    }

    /// `Op::Rewind`'s `files`.
    pub fn files(self) -> bool {
        self != RewindChoice::ConversationOnly
    }

    /// The list's heading: with "Conversation only" the files stay.
    pub fn heading(self) -> &'static str {
        if self.files() {
            "Files that will change"
        } else {
            "Files stay as they are"
        }
    }

    /// The text above the buttons. "Files only" keeps the conversation, so only the last
    /// sentence applies.
    pub fn note(self) -> &'static str {
        if self.conversation() {
            "Messages after this one leave the conversation. What came before stays in the \
             model's cache, so nothing is read again. This cannot be undone."
        } else {
            "This cannot be undone."
        }
    }

    /// The rewind changes files: the main button is a solid danger one. While the preview
    /// is on its way, a choice with files counts as changing them.
    pub fn changes_files(self, preview: Option<&[FileChangeSummary]>) -> bool {
        self.files() && preview.is_none_or(|f| !f.is_empty())
    }
}

/// The message's first line, without the spaces around it.
pub fn first_line(message: &str) -> &str {
    message
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

/// The toast after a rewind: "Rewound · restored 2 files. What they held is kept with this
/// session.", in the engine's notice's words (`REWOUND_RESTORED_*`), or "Rewound" when no
/// file goes back (6.7, 6.10).
pub fn toast(files: usize) -> String {
    use low_view::words;
    match files {
        0 => "Rewound".to_string(),
        1 => format!("Rewound · {}", words::REWOUND_RESTORED_ONE),
        n => format!(
            "Rewound · {}",
            words::fill(words::REWOUND_RESTORED_MANY, &[("n", &n.to_string())])
        ),
    }
}

/// The rewind dialog, while it is open.
#[derive(Debug, Default)]
pub struct RewindDialog {
    open: Option<Rewinding>,
}

#[derive(Debug)]
struct Rewinding {
    to: ItemId,
    /// The whole message, for the composer afterwards.
    message: String,
    choice: usize,
    /// When the preview was asked for, and the changed files then: when they change, the
    /// engine's answer is out of date (`AppState` drops it) and it is asked again.
    asked: Option<(f64, Vec<(String, super::FileVersion)>)>,
    /// The dialog has not been drawn yet: its focus starts afresh.
    fresh: bool,
}

impl RewindDialog {
    /// Open the dialog for a user message: its transcript item and its text.
    pub fn open(&mut self, to: ItemId, message: &str) {
        self.open = Some(Rewinding {
            to,
            message: message.to_string(),
            choice: 0,
            asked: None,
            fresh: true,
        });
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The message it is open for.
    pub fn target(&self) -> Option<ItemId> {
        self.open.as_ref().map(|r| r.to)
    }

    pub fn close(&mut self) {
        self.open = None;
    }
}

fn fingerprint(state: &AppState) -> Vec<(String, super::FileVersion)> {
    state
        .changes
        .iter()
        .map(|f| (f.path.clone(), super::FileVersion::of(f)))
        .collect()
}

fn same_changes(state: &AppState, then: &[(String, super::FileVersion)]) -> bool {
    then.len() == state.changes.len()
        && then
            .iter()
            .zip(&state.changes)
            .all(|((p, v), f)| *p == f.path && *v == super::FileVersion::of(f))
}

/// The dialog, while it is open. Esc and Cancel close it; "Rewind" sends `Op::Rewind`, then
/// asks the shell to put the message back in the composer (when the conversation goes back)
/// and to confirm it in a toast. During a turn "Rewind" is disabled ("Stop the turn first")
/// with a ghost "Stop turn" beside it.
pub fn show(
    ctx: &Context,
    state: &AppState,
    dialog: &mut RewindDialog,
    out: &mut Vec<InspectorAction>,
) {
    let Some(r) = dialog.open.as_mut() else {
        return;
    };
    if r.fresh {
        Dialog::reset(ctx, DIALOG);
        r.fresh = false;
    }
    let now = ctx.input(|i| i.time);
    let preview = state
        .rewind_preview
        .as_ref()
        .filter(|(to, _)| *to == r.to)
        .map(|(_, files)| files.as_slice());
    if preview.is_none()
        && r.asked
            .as_ref()
            .is_none_or(|(_, then)| !same_changes(state, then))
    {
        out.push(InspectorAction::Op(Op::RewindPreview { to: r.to }));
        r.asked = Some((now, fingerprint(state)));
    }
    let since = r.asked.as_ref().map_or(now, |(at, _)| *at);
    let busy = state.busy;
    let look = look_of(ctx);
    let inner_w = look.tokens().layout.dialog_w - 2.0 * (look.tokens().space.sp20 + 1.0);
    let quote = format!(
        "\u{201C}{}\u{201D}",
        cut(ctx, first_line(&r.message), inner_w)
    );
    // Cancel is the default either way: the rewind cannot be undone. The main button is a
    // solid danger one when files change, a primary one when they do not, and disabled
    // during a turn ("Stop the turn first").
    let now_chosen = RewindChoice::ALL[r.choice.min(2)];
    let mut d = Dialog::new(DIALOG, TITLE)
        .text(quote)
        .action(DialogAction::cancel("Cancel"));
    d = if now_chosen.changes_files(preview) {
        d.destructive()
    } else {
        d.cancel_default()
    };
    let main = DialogAction::main(ACTION);
    d = d.action(if busy {
        main.disabled(STOP_FIRST)
    } else {
        main
    });
    let mut stop = false;
    let choice = &mut r.choice;
    let notes: &[String] = if preview.is_some() {
        &state.rewind_notes
    } else {
        &[]
    };
    let outcome = d.show(ctx, |ui| {
        contents(ui, choice, preview, notes, since, busy, &mut stop);
    });
    if stop {
        out.push(InspectorAction::Op(Op::Interrupt));
    }
    let chosen = RewindChoice::ALL[r.choice.min(2)];
    match outcome {
        Some(DialogOutcome::Action(_)) if !busy => {
            let restored = if chosen.files() {
                preview.map_or(0, <[_]>::len)
            } else {
                0
            };
            out.push(InspectorAction::Op(Op::Rewind {
                to: r.to,
                conversation: chosen.conversation(),
                files: chosen.files(),
            }));
            if chosen.conversation() {
                out.push(InspectorAction::OldMessage(r.message.clone()));
            }
            out.push(InspectorAction::Toast(toast(restored)));
            dialog.close();
        }
        Some(DialogOutcome::Cancelled) => dialog.close(),
        _ => {}
    }
}

/// The radios, the files the rewind changes, the preview's notes, what it does, and during
/// a turn the disabled "Rewind" with "Stop turn" beside it.
fn contents(
    ui: &mut Ui,
    choice: &mut usize,
    preview: Option<&[FileChangeSummary]>,
    notes: &[String],
    since: f64,
    busy: bool,
    stop: &mut bool,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    ui.add(RadioGroup::new(
        "Rewind",
        choice,
        RewindChoice::ALL.map(RewindChoice::label),
    ));
    let chosen = RewindChoice::ALL[(*choice).min(2)];
    let stays = !chosen.files();
    let faint = if stays { c.text_disabled } else { c.text_muted };
    ui.add_space(t.space.sp8);
    let head = weighted(Type::Small, 500, faint, ui);
    super::text_in(ui, chosen.heading(), head, Fit::Truncate(w));
    match preview {
        None => {
            ui.add(Skeleton::lines(3).after(since));
        }
        Some([]) => {
            text(ui, NO_FILES, Type::Ui, faint, Fit::Wrap(w));
        }
        Some(files) => {
            revert::outcome_rows(ui, "inspector-rewind-files", files, VISIBLE_ROWS, stays)
        }
    }
    let lines = low_view::app::review::rewind_notes(notes, chosen.files());
    if !lines.is_empty() {
        ui.add_space(t.space.sp8);
        for line in lines {
            text(ui, line, Type::Ui, c.text_muted, Fit::Wrap(w));
        }
    }
    ui.add_space(t.space.sp8);
    text(ui, chosen.note(), Type::Ui, c.text_muted, Fit::Wrap(w));
    if busy {
        // "Stop turn" beside the disabled main button, at the right.
        ui.add_space(t.space.sp8);
        let ghost = Button::new(names::STOP_TURN).ghost().large().in_dialog();
        ui.allocate_ui_with_layout(
            vec2(w, look.size.control_lg),
            Layout::right_to_left(Align::Center),
            |ui| {
                if ui.add(ghost).clicked() {
                    *stop = true;
                }
            },
        );
    }
}

/// A line cut with an ellipsis to fit `max` in `ui` type.
fn cut(ctx: &Context, line: &str, max: f32) -> String {
    let look = look_of(ctx);
    // The quotes around it take their room too.
    let fits = |s: &str| look.text_width(ctx, &format!("\u{201C}{s}\u{201D}"), Type::Ui) <= max;
    if fits(line) {
        return line.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect::<String>() + "\u{2026}";
        if fits(&s) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_string()
        + "\u{2026}"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(created: bool) -> FileChangeSummary {
        FileChangeSummary {
            path: "a.rs".into(),
            created,
            added: 1,
            removed: 0,
            edits: 1,
            ..Default::default()
        }
    }

    /// The flags of each radio, and the words of 6.10.
    #[test]
    fn the_choices_follow_section_6_10() {
        use RewindChoice::*;
        let flags: Vec<(bool, bool)> = RewindChoice::ALL
            .iter()
            .map(|c| (c.conversation(), c.files()))
            .collect();
        assert_eq!(flags, [(true, true), (true, false), (false, true)]);
        assert_eq!(ConversationOnly.heading(), "Files stay as they are");
        assert_eq!(ConversationAndFiles.heading(), "Files that will change");
        assert!(
            ConversationAndFiles
                .note()
                .starts_with("Messages after this one leave")
        );
        assert_eq!(FilesOnly.note(), "This cannot be undone.");
        assert!(ConversationAndFiles.changes_files(None));
        assert!(!ConversationAndFiles.changes_files(Some(&[])));
        assert!(FilesOnly.changes_files(Some(&[file(false)])));
        assert!(!ConversationOnly.changes_files(Some(&[file(true)])));
        assert_eq!(first_line("\n  Fix it.  \nmore"), "Fix it.");
        assert_eq!(toast(0), "Rewound");
        assert_eq!(
            toast(2),
            "Rewound · restored 2 files. What they held is kept with this session."
        );
        assert_eq!(
            toast(1),
            "Rewound · restored 1 file. What it held is kept with this session."
        );
    }
}
